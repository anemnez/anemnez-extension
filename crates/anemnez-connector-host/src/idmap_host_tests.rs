//! The id map's host against a chain that judges each append as the spec says: a moved tail is `Moved`, a newer fence
//! `Fenced`. ManualClock, never a sleep.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anemnez_clock::{Backoff, ManualClock};
use anemnez_connector::idmap::{IdMap, Record};

use super::*;

/// How the chain answers one append.
#[derive(Clone, Copy, Debug)]
enum Then {
    /// Judge it and answer plainly.
    Plain,
    /// Judge it, land it if it may, and answer Unclear.
    LandedUnclear,
    /// Answer Unclear without landing it.
    LostUnclear,
    /// Never answer.
    Hang,
}

#[derive(Default)]
struct Chain {
    records: Mutex<Vec<(u64, Record)>>,
    script: Mutex<VecDeque<Then>>,
    appends: AtomicU64,
    /// Yields before each answer, from a seeded draw, so concurrent mints interleave.
    yields: Mutex<Option<u64>>,
    /// At most this many records a read, so a page ends short of the tail.
    page: Mutex<Option<usize>>,
}

impl Chain {
    fn new() -> Arc<Chain> {
        Arc::new(Chain::default())
    }

    fn then(&self, then: Then) {
        self.script.lock().expect("the chain").push_back(then);
    }

    fn mapped(&self) -> Vec<Record> {
        self.records.lock().expect("the chain").iter().map(|(_, r)| r.clone()).collect()
    }

    /// A record from another holder, under `fence`.
    fn put(&self, fence: u64, record: Record) {
        self.records.lock().expect("the chain").push((fence, record));
    }

    async fn yield_some(&self) {
        let n = {
            let mut seed = self.yields.lock().expect("the chain");
            match seed.as_mut() {
                None => 0,
                Some(s) => {
                    *s ^= *s << 13;
                    *s ^= *s >> 7;
                    *s ^= *s << 17;
                    *s % 4
                }
            }
        };
        for _ in 0..n {
            tokio::task::yield_now().await;
        }
    }
}

impl MapChain for Chain {
    fn append<'a>(&'a self, record: &'a Record, at: u64, fence: u64, _bound: Duration) -> Answer<'a, Appended> {
        Box::pin(async move {
            self.appends.fetch_add(1, Ordering::SeqCst);
            self.yield_some().await;
            let then = self.script.lock().expect("the chain").pop_front().unwrap_or(Then::Plain);
            if let Then::Hang = then {
                return std::future::pending().await;
            }
            if let Then::LostUnclear = then {
                return Appended::Unclear;
            }
            let judged = {
                let mut records = self.records.lock().expect("the chain");
                if records.iter().any(|(f, _)| *f > fence) {
                    Appended::Fenced
                } else if records.len() as u64 != at {
                    Appended::Moved { tail: records.len() as u64 }
                } else {
                    records.push((fence, record.clone()));
                    Appended::Recorded { seq: records.len() as u64 }
                }
            };
            match then {
                Then::LandedUnclear => Appended::Unclear,
                Then::Plain | Then::LostUnclear | Then::Hang => judged,
            }
        })
    }

    fn since(&self, from: u64, _bound: Duration) -> Answer<'_, Since> {
        Box::pin(async move {
            self.yield_some().await;
            let page = self.page.lock().expect("the chain").unwrap_or(usize::MAX);
            let records = self.records.lock().expect("the chain");
            let after: Vec<_> = records
                .iter()
                .enumerate()
                .skip(from as usize)
                .take(page)
                .map(|(i, (_, r))| (i as u64 + 1, r.clone()))
                .collect();
            let through = after.last().map_or(from, |(seq, _)| *seq);
            Since::Read { records: after, through, tail: records.len() as u64 }
        })
    }
}

fn policy(fence: u64) -> MintPolicy {
    MintPolicy {
        prefix: "tracker:".into(),
        fence,
        backoff: Backoff {
            initial: Duration::from_millis(100),
            factor: 2,
            max: Duration::from_secs(1),
            jitter_permille: 0,
        },
    }
}

/// Draws that differ per host and per draw: host `h`'s n-th id.
fn draws(h: u8) -> Draw {
    let n = Arc::new(AtomicU64::new(0));
    Arc::new(move || {
        let mut bytes = [h; 16];
        bytes[8..].copy_from_slice(&n.fetch_add(1, Ordering::SeqCst).to_be_bytes());
        bytes
    })
}

fn host(chain: &Arc<Chain>, clock: &ManualClock, fence: u64, h: u8) -> IdMaps {
    let as_chain: Arc<dyn MapChain> = chain.clone();
    IdMaps::new(as_chain, clock.clock(), policy(fence), draws(h), &[], 0)
}

const BOUND: Duration = Duration::from_secs(30);

fn id(minted: &Minted) -> &str {
    match minted {
        Minted::Id(id) => id,
        Minted::NotYet { why } => panic!("no id: {why}"),
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_new_key_is_minted_once_and_answered_from_the_fold() {
    let (chain, clock) = (Chain::new(), ManualClock::new());
    let maps = host(&chain, &clock, 1, 1);
    let first = maps.mint("acme.atlassian.net", "10001", "b1", BOUND).await;
    assert!(id(&first).starts_with("tracker:") && id(&first).len() == "tracker:".len() + 26, "{first:?}");
    assert_eq!(maps.mint("acme.atlassian.net", "10001", "b1", BOUND).await, first);
    assert_eq!(chain.appends.load(Ordering::SeqCst), 1, "the second answer came from the fold");
}

#[tokio::test(flavor = "current_thread")]
async fn two_hosts_with_a_stale_fold_answer_the_first_mapped() {
    let (chain, clock) = (Chain::new(), ManualClock::new());
    let (a, b) = (host(&chain, &clock, 1, 1), host(&chain, &clock, 1, 2));
    let first = a.mint("site", "10001", "b1", BOUND).await;
    assert_eq!(b.id_of("site", "10001"), None, "b's fold is stale");
    assert_eq!(b.mint("site", "10001", "b1", BOUND).await, first, "b's append is Moved, reads, and adopts");
    assert_eq!(chain.mapped().len(), 1, "one Mapped for the key");
}

#[tokio::test(flavor = "current_thread")]
async fn a_stale_holders_append_is_refused_before_it_learns_it_lost() {
    let (chain, clock) = (Chain::new(), ManualClock::new());
    let old = host(&chain, &clock, 1, 1);
    chain.put(
        2,
        Record::Mapped { id: "tracker:new".into(), host: "site".into(), key: "9".into(), binding: "b1".into() },
    );
    let answer = old.mint("site", "10001", "b1", BOUND).await;
    assert!(matches!(&answer, Minted::NotYet { why } if why.starts_with("deposed")), "{answer:?}");
    let appends = chain.appends.load(Ordering::SeqCst);
    assert!(matches!(old.mint("site", "10002", "b1", BOUND).await, Minted::NotYet { .. }));
    assert_eq!(chain.appends.load(Ordering::SeqCst), appends, "a deposed host appends no more");
    assert_eq!(chain.mapped().len(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn a_short_page_never_skips_another_hosts_mapped() {
    let (chain, clock) = (Chain::new(), ManualClock::new());
    let (a, b) = (host(&chain, &clock, 1, 1), host(&chain, &clock, 1, 2));
    a.mint("site", "10001", "b1", BOUND).await;
    let theirs = a.mint("site", "10002", "b1", BOUND).await;
    *chain.page.lock().expect("the chain") = Some(1);
    assert_eq!(b.mint("site", "10002", "b1", BOUND).await, theirs, "the second page holds the key's first Mapped");
    assert_eq!(chain.mapped().len(), 2, "no second Mapped for the key");
}

#[tokio::test(flavor = "current_thread")]
async fn a_cancelled_mint_frees_its_key_at_its_deadline() {
    let (chain, clock) = (Chain::new(), ManualClock::new());
    let maps = host(&chain, &clock, 1, 1);
    chain.then(Then::Hang);
    let first = tokio::spawn({
        let maps = maps.clone();
        async move { maps.mint("site", "10001", "b1", BOUND).await }
    });
    clock.settle().await;
    let joined = tokio::spawn({
        let maps = maps.clone();
        async move { maps.mint("site", "10001", "b1", BOUND * 2).await }
    });
    clock.settle().await;
    first.abort();
    clock.settle().await;
    assert!(!joined.is_finished(), "the cancelled flight holds its key to its deadline, no longer");
    clock.advance(BOUND).await;
    clock.settle().await;
    assert!(joined.is_finished(), "past the flight's deadline the joiner flew its own");
    let answer = joined.await.expect("the task");
    assert!(matches!(answer, Minted::Id(_)), "{answer:?}");
    assert_eq!(maps.mint("site", "10001", "b1", BOUND).await, answer, "and the key answers from the fold after");
}

#[tokio::test(flavor = "current_thread")]
async fn an_unclear_append_that_landed_is_ours() {
    let (chain, clock) = (Chain::new(), ManualClock::new());
    let maps = host(&chain, &clock, 1, 1);
    chain.then(Then::LandedUnclear);
    let answer = maps.mint("site", "10001", "b1", BOUND).await;
    assert_eq!(
        chain.mapped(),
        vec![Record::Mapped { id: id(&answer).into(), host: "site".into(), key: "10001".into(), binding: "b1".into() }]
    );
    assert_eq!(chain.appends.load(Ordering::SeqCst), 1, "read, never appended twice");
}

#[tokio::test(flavor = "current_thread")]
async fn an_unclear_append_that_was_lost_goes_again_with_the_same_id() {
    let (chain, clock) = (Chain::new(), ManualClock::new());
    let maps = host(&chain, &clock, 1, 1);
    chain.then(Then::LostUnclear);
    let answer = maps.mint("site", "10001", "b1", BOUND).await;
    assert_eq!(chain.appends.load(Ordering::SeqCst), 2);
    assert_eq!(chain.mapped().len(), 1);
    assert_eq!(IdMap::fold(&chain.mapped()).id_of("site", "10001"), Some(id(&answer)), "the same id went again");
}

#[tokio::test(flavor = "current_thread")]
async fn a_second_caller_waits_only_to_its_own_bound() {
    let (chain, clock) = (Chain::new(), ManualClock::new());
    let maps = host(&chain, &clock, 1, 1);
    chain.then(Then::Hang);
    let first = tokio::spawn({
        let maps = maps.clone();
        async move { maps.mint("site", "10001", "b1", Duration::from_secs(60)).await }
    });
    clock.settle().await;
    let second = tokio::spawn({
        let maps = maps.clone();
        async move { maps.mint("site", "10001", "b1", Duration::from_secs(5)).await }
    });
    clock.settle().await;
    clock.advance(Duration::from_secs(5)).await;
    clock.settle().await;
    assert!(second.is_finished(), "the second caller answered at its own bound");
    let answer = second.await.expect("the task");
    assert!(matches!(&answer, Minted::NotYet { why } if why.contains("another caller")), "{answer:?}");
    assert!(!first.is_finished(), "the first still runs to its own bound");
    first.abort();
}

/// Seeded walk: three hosts, each with a stale fold, race mints for two keys over a chain that answers plainly,
/// lands-and-answers-Unclear or loses-and-answers-Unclear, reads in short pages, with interleaving yields. Every answered id is the
/// chain's first Mapped for its key, and the chain holds no second.
#[tokio::test(flavor = "current_thread")]
async fn racing_mints_answer_only_the_chains_first_mapped() {
    for seed in 1..=300u64 {
        let (chain, clock) = (Chain::new(), ManualClock::new());
        *chain.yields.lock().expect("the chain") = Some(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        *chain.page.lock().expect("the chain") = Some(usize::try_from(seed % 3 + 1).expect("small"));
        let mut s = seed;
        for _ in 0..12 {
            s = s.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            chain.then(match (s >> 33) % 4 {
                0 => Then::LandedUnclear,
                1 => Then::LostUnclear,
                _ => Then::Plain,
            });
        }
        let hosts: Vec<_> = (1..=3).map(|h| host(&chain, &clock, 1, h)).collect();
        let mints = hosts.iter().flat_map(|maps| {
            ["10001", "10002"].map(|key| {
                let maps = maps.clone();
                tokio::spawn(async move { (key, maps.mint("site", key, "b1", BOUND).await) })
            })
        });
        let mut answers = Vec::new();
        for mint in mints.collect::<Vec<_>>() {
            answers.push(mint.await.expect("the task"));
        }
        let fold = IdMap::fold(&chain.mapped());
        assert_eq!(fold.duplicates(), 0, "seed {seed}: a second Mapped reached the chain");
        for (key, answer) in answers {
            assert_eq!(fold.id_of("site", key), Some(id(&answer)), "seed {seed}: key {key}");
        }
    }
}

#[test]
fn base32_is_rfc4648_lowercase_unpadded() {
    assert_eq!(base32([0; 16]), "a".repeat(26));
    assert_eq!(base32([0xff; 16]), format!("{}4", "7".repeat(25)));
}

/// An id another host minted resolves through a stale fold: the chain is read to its tail, a short page at a time,
/// before anything is said. Red with resolve answering from the fold alone.
#[tokio::test(flavor = "current_thread")]
async fn another_hosts_id_resolves_through_a_stale_fold() {
    let (chain, clock) = (Chain::new(), ManualClock::new());
    let (a, b) = (host(&chain, &clock, 1, 1), host(&chain, &clock, 1, 2));
    for key in ["10001", "10002", "10003"] {
        a.mint("site", key, "b1", BOUND).await;
    }
    let theirs = a.id_of("site", "10003").expect("a minted it");
    *chain.page.lock().expect("the chain") = Some(1);
    assert_eq!(b.resolve(&theirs, BOUND).await, Resolved::Key { host: "site".into(), key: "10003".into() });
    assert_eq!(b.tail().0, 3, "read to the chain's tail");
}

/// An id no host minted is Unknown, said only once the chain is read whole; a read that never reaches the tail is
/// NotYet at the bound, never Unknown (rule 5). Red with Unknown said from a stale fold.
#[tokio::test(flavor = "current_thread")]
async fn an_unminted_id_is_unknown_only_once_the_chain_is_read_whole() {
    let (chain, clock) = (Chain::new(), ManualClock::new());
    let (a, b) = (host(&chain, &clock, 1, 1), host(&chain, &clock, 1, 2));
    a.mint("site", "10001", "b1", BOUND).await;
    assert_eq!(b.resolve("tracker:nevermintedhere", BOUND).await, Resolved::Unknown);
    assert_eq!(b.tail().0, 1, "unknown was said with the chain read to its tail");

    let c = host(&chain, &clock, 1, 3);
    *chain.page.lock().expect("the chain") = Some(0);
    let stuck = tokio::spawn(async move { c.resolve("tracker:nevermintedhere", Duration::from_secs(5)).await });
    for _ in 0..20 {
        clock.settle().await;
        clock.advance(Duration::from_secs(1)).await;
    }
    clock.settle().await;
    let answer = stuck.await.expect("the task");
    assert!(matches!(&answer, Resolved::NotYet { why } if why.contains("bound")), "{answer:?}");
}
