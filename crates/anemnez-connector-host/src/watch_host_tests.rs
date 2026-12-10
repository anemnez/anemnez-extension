//! The watch host's rows, over a scripted vendor and chain on a manual clock: the mark moves only once its record is on
//! the chain; an unanswered append is settled by reading the chain, never by asking the vendor again; a refused append
//! the chain doesn't hold goes again on Backoff with the same facts; a vendor's wait holds the next ask; and a
//! subscription gone stops, said.

use std::collections::VecDeque;
use std::sync::Mutex;

use anemnez_clock::Backoff;

use super::*;
use crate::tests::{NAME, pki, world};

const SEC: Duration = Duration::from_secs(1);

/// A long-poll's policy: period 0, so an answer is asked after at once.
fn policy() -> WatchPolicy {
    WatchPolicy {
        period: Duration::ZERO,
        bound: SEC * 30,
        backoff: Backoff { initial: SEC, factor: 2, max: SEC * 60, jitter_permille: 0 },
        said_after: 3,
    }
}

fn rate() -> RatePolicy {
    RatePolicy { max_wait: SEC * 900, backoff: Backoff { initial: SEC, factor: 2, max: SEC * 60, jitter_permille: 0 } }
}

/// A vendor answering each ask from its script, then never; each ask's mark is kept.
#[derive(Default)]
struct Vendor {
    answers: Mutex<VecDeque<Polled>>,
    marks: watch::Sender<Vec<Option<String>>>,
}

impl Vendor {
    fn of(answers: Vec<Polled>) -> Arc<Vendor> {
        Arc::new(Vendor { answers: Mutex::new(answers.into()), marks: watch::channel(Vec::new()).0 })
    }
}

impl Poll for Vendor {
    fn ask<'a>(&'a self, _client: &'a Client, mark: Option<&'a str>, _bound: Duration) -> Answer<'a, Polled> {
        let next = self.answers.lock().expect("the script").pop_front();
        self.marks.send_modify(|marks| marks.push(mark.map(str::to_owned)));
        Box::pin(async move {
            match next {
                Some(polled) => polled,
                None => std::future::pending().await,
            }
        })
    }
}

/// A chain answering each append and read from its script, an append only once `open`; each append is kept.
struct Chained {
    appends: Mutex<VecDeque<Appended>>,
    reads: Mutex<VecDeque<Chain>>,
    open: watch::Receiver<bool>,
    appended: watch::Sender<Vec<(u64, String, String)>>,
}

fn chained(appends: Vec<Appended>, reads: Vec<Chain>) -> (Arc<Chained>, watch::Sender<bool>) {
    let (open_tx, open) = watch::channel(true);
    let chain = Chained {
        appends: Mutex::new(appends.into()),
        reads: Mutex::new(reads.into()),
        open,
        appended: watch::channel(Vec::new()).0,
    };
    (Arc::new(chain), open_tx)
}

impl Records for Chained {
    fn append<'a>(&'a self, record: u64, facts: &'a str, mark: &'a str, _bound: Duration) -> Answer<'a, Appended> {
        self.appended.send_modify(|kept| kept.push((record, facts.to_owned(), mark.to_owned())));
        let next = self.appends.lock().expect("the script").pop_front();
        let mut open = self.open.clone();
        Box::pin(async move {
            let _ = open.wait_for(|open| *open).await;
            match next {
                Some(appended) => appended,
                None => std::future::pending().await,
            }
        })
    }

    fn read<'a>(&'a self, _record: u64, _bound: Duration) -> Answer<'a, Chain> {
        let next = self.reads.lock().expect("the script").pop_front();
        Box::pin(async move {
            match next {
                Some(found) => found,
                None => std::future::pending().await,
            }
        })
    }
}

fn changed(facts: &str, mark: &str) -> Polled {
    Polled::Changed { facts: facts.into(), mark: mark.into(), poll_interval: None, signal: Signal::default() }
}

/// A host over `vendor` and `chain`, from `resumed`, on the world's client and clock.
fn started(w: &crate::tests::World, vendor: &Arc<Vendor>, chain: &Arc<Chained>, resumed: Resumed) -> WatchHost {
    let poll = Arc::clone(vendor) as Arc<dyn Poll>;
    let records = Arc::clone(chain) as Arc<dyn Records>;
    WatchHost::start(policy(), rate(), poll, records, w.client.clone(), w.clock.clock(), resumed)
}

/// The host's view once `ready` holds of it.
async fn once(host: &WatchHost, ready: impl Fn(&Seen) -> bool) -> Seen {
    host.seen().wait_for(|seen| ready(seen)).await.expect("the host runs").clone()
}

/// A changed answer's facts are recorded, and only then does the next ask carry its mark: while the append is out, the
/// mark stands where the chain is (CONNECTOR §4; Telegram's an-update-is-kept-before-its-offset-moves). Red with the
/// mark moved on the answer.
#[tokio::test]
async fn a_changed_answer_is_recorded_before_its_mark_moves() {
    let w = world(&[443], &pki(&[NAME]));
    let vendor = Vendor::of(vec![changed("u1", "m1")]);
    let (chain, open) = chained(vec![Appended::Recorded], vec![]);
    open.send_replace(false);
    let resumed = Resumed { recorded: 4, mark: Some("m0".into()) };
    let host = started(&w, &vendor, &chain, resumed);
    chain.appended.subscribe().wait_for(|kept| kept.len() == 1).await.expect("appended");
    assert_eq!(chain.appended.borrow()[0], (5, "u1".to_owned(), "m1".to_owned()), "one past the chain's record");
    let seen = host.seen().borrow().clone();
    assert_eq!((seen.recorded, seen.mark.as_deref()), (4, Some("m0")), "the mark stands while its record is out");
    assert_eq!(vendor.marks.borrow().as_slice(), [Some("m0".to_owned())], "asked once, from the chain's mark");
    open.send_replace(true);
    let seen = once(&host, |seen| seen.recorded == 5).await;
    assert_eq!(seen.mark.as_deref(), Some("m1"));
    vendor.marks.subscribe().wait_for(|marks| marks.len() == 2).await.expect("asked again");
    assert_eq!(vendor.marks.borrow()[1].as_deref(), Some("m1"), "the next ask starts past the record");
}

/// An append that goes unanswered is settled by reading the chain: found ours, the record stands and the mark moves,
/// and the vendor is never asked for those facts again (rule 5). Red with an unclear append re-asked of the vendor.
#[tokio::test]
async fn an_unanswered_append_is_settled_by_the_chain_never_by_the_vendor() {
    let w = world(&[443], &pki(&[NAME]));
    let vendor = Vendor::of(vec![changed("u1", "m1")]);
    let (chain, _open) = chained(vec![Appended::Unclear], vec![Chain::Ours]);
    let host = started(&w, &vendor, &chain, Resumed::default());
    let seen = once(&host, |seen| seen.recorded == 1).await;
    assert_eq!(seen.mark.as_deref(), Some("m1"));
    assert_eq!(chain.appended.borrow().len(), 1, "appended once: the read settled it");
    vendor.marks.subscribe().wait_for(|marks| marks.len() == 2).await.expect("asked again");
    assert_eq!(vendor.marks.borrow().as_slice(), [None, Some("m1".to_owned())], "never the same facts asked twice");
}

/// A refused append the chain doesn't hold goes again on Backoff, never at once, as the same record with the same facts
/// and mark: the facts are in hand, so the vendor isn't asked (D's [refused-then-absent-waits]).
#[tokio::test]
async fn a_refused_append_the_chain_lacks_goes_again_with_the_same_facts() {
    let w = world(&[443], &pki(&[NAME]));
    let vendor = Vendor::of(vec![changed("u1", "m1")]);
    let (chain, _open) =
        chained(vec![Appended::Refused { why: "tail moved".into() }, Appended::Recorded], vec![Chain::Absent]);
    let host = started(&w, &vendor, &chain, Resumed::default());
    once(&host, |seen| matches!(seen.state, State::Backing { .. })).await;
    assert_eq!(chain.appended.borrow().len(), 1, "never again at once");
    w.clock.advance(SEC).await;
    let seen = once(&host, |seen| seen.recorded == 1).await;
    assert_eq!(seen.mark.as_deref(), Some("m1"));
    let kept = chain.appended.borrow().clone();
    assert_eq!(kept, [(1, "u1".to_owned(), "m1".to_owned()), (1, "u1".to_owned(), "m1".to_owned())]);
    assert_eq!(vendor.marks.borrow().first(), Some(&None), "the vendor was asked for these facts once");
}

/// The vendor's wait holds the next ask: an answer saying retry after 5 s leaves the watch idle until then (§2's rate,
/// Telegram's 429 `retry_after`), even under a long-poll's period 0.
#[tokio::test]
async fn a_vendors_wait_holds_the_next_ask() {
    let w = world(&[443], &pki(&[NAME]));
    let start = w.clock.clock().now_host();
    let waited = Signal { retry_after: Some(SEC * 5), ..Signal::default() };
    let vendor = Vendor::of(vec![Polled::Unchanged { poll_interval: None, signal: waited }]);
    let (chain, _open) = chained(vec![], vec![]);
    let host = started(&w, &vendor, &chain, Resumed::default());
    let seen = once(&host, |seen| matches!(seen.state, State::Idle { next } if next > start)).await;
    assert_eq!(seen.state, State::Idle { next: start.plus(SEC * 5) }, "idle until the vendor's wait ends");
    assert_eq!(vendor.marks.borrow().len(), 1, "not asked again inside it");
}

/// A subscription the vendor no longer answers is a stop, said once, and nothing more is asked.
#[tokio::test]
async fn a_subscription_gone_stops_and_is_said() {
    let w = world(&[443], &pki(&[NAME]));
    let vendor = Vendor::of(vec![Polled::Gone { why: "404: the bot was removed".into() }]);
    let (chain, _open) = chained(vec![], vec![]);
    let host = started(&w, &vendor, &chain, Resumed::default());
    let seen = once(&host, |seen| matches!(seen.state, State::Stopped { .. })).await;
    assert_eq!(seen.said.total, 1);
    assert!(seen.said.newest[0].contains("404"), "{:?}", seen.said);
    w.clock.advance(SEC * 120).await;
    assert_eq!(vendor.marks.borrow().len(), 1, "a stopped watch asks nothing more");
}
