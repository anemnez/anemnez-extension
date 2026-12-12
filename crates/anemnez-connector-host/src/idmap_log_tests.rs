//! The id map log's rows: an append lands only at the tail and under the newest fence, every record reads back by seq
//! after a restart, and the id map's own host mints over it, one id per key across two holders.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use anemnez_clock::{Backoff, ManualClock};

use super::*;
use crate::idmap_host::{Draw, IdMaps, MintPolicy, Minted};

const BOUND: Duration = Duration::from_secs(5);

fn mapped(id: &str, key: &str) -> Record {
    Record::Mapped { id: id.into(), host: "slack.com".into(), key: key.into(), binding: "b1".into() }
}

fn open(dir: &Path) -> LogMapChain {
    LogMapChain::open(dir, ManualClock::new().clock()).expect("opened").0
}

async fn read(chain: &LogMapChain, from: u64) -> (Vec<(u64, Record)>, u64, u64) {
    match chain.since(from, BOUND).await {
        Since::Read { records, through, tail } => (records, through, tail),
        other @ (Since::Unclear | Since::Refused { .. }) => panic!("the log didn't read: {other:?}"),
    }
}

/// Records number from 1: each append lands at the tail it names, and a read after a seq answers every record past
/// it, with the seq it read through and the tail. Red with seq taken as the stream's position (from 0).
#[tokio::test]
async fn an_append_lands_at_its_tail_and_reads_back_by_seq() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let chain = open(dir.path());
    assert_eq!(read(&chain, 0).await, (vec![], 0, 0), "an empty chain's tail is 0");
    assert_eq!(chain.append(&mapped("tracker:a", "C1"), 0, 1, BOUND).await, Appended::Recorded { seq: 1 });
    let moved = Record::Moved { id: "tracker:a".into(), key: "C9".into() };
    assert_eq!(chain.append(&moved, 1, 1, BOUND).await, Appended::Recorded { seq: 2 });
    assert_eq!(read(&chain, 0).await, (vec![(1, mapped("tracker:a", "C1")), (2, moved.clone())], 2, 2));
    assert_eq!(read(&chain, 1).await, (vec![(2, moved)], 2, 2), "only what is after seq 1");
}

/// An append conditional on a tail that moved is refused with the tail now, and nothing lands. Red with the append
/// unconditional: the stale one would land as seq 2.
#[tokio::test]
async fn an_append_at_a_tail_that_moved_is_refused_with_the_tail() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let chain = open(dir.path());
    assert_eq!(chain.append(&mapped("tracker:a", "C1"), 0, 1, BOUND).await, Appended::Recorded { seq: 1 });
    assert_eq!(chain.append(&mapped("tracker:b", "C1"), 0, 1, BOUND).await, Appended::Moved { tail: 1 });
    assert_eq!(read(&chain, 0).await.2, 1, "the stale append never landed");
}

/// A record under an older fence than the newest on the chain is refused, Fenced: its holder is deposed. The same
/// fence, or a newer one, appends. Red with the fence unread.
#[tokio::test]
async fn an_older_fence_than_the_chains_newest_is_fenced() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let chain = open(dir.path());
    assert_eq!(chain.append(&mapped("tracker:a", "C1"), 0, 7, BOUND).await, Appended::Recorded { seq: 1 });
    assert_eq!(chain.append(&mapped("tracker:b", "C2"), 1, 6, BOUND).await, Appended::Fenced);
    assert_eq!(chain.append(&mapped("tracker:b", "C2"), 1, 7, BOUND).await, Appended::Recorded { seq: 2 });
    assert_eq!(chain.append(&mapped("tracker:c", "C3"), 2, 8, BOUND).await, Appended::Recorded { seq: 3 });
    assert_eq!(chain.append(&mapped("tracker:d", "C4"), 3, 7, BOUND).await, Appended::Fenced, "8 now stands");
}

/// Every record, and the newest fence, read back after the log is closed and opened again.
#[tokio::test]
async fn the_chain_reads_back_after_a_restart() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let chain = open(dir.path());
    assert_eq!(chain.append(&mapped("tracker:a", "C1"), 0, 4, BOUND).await, Appended::Recorded { seq: 1 });
    chain.close().await;
    let again = open(dir.path());
    assert_eq!(read(&again, 0).await, (vec![(1, mapped("tracker:a", "C1"))], 1, 1));
    assert_eq!(again.append(&mapped("tracker:b", "C2"), 1, 3, BOUND).await, Appended::Fenced, "fence 4 still stands");
}

fn policy(fence: u64) -> MintPolicy {
    let backoff =
        Backoff { initial: Duration::from_millis(100), factor: 2, max: Duration::from_secs(1), jitter_permille: 0 };
    MintPolicy { prefix: "tracker:".into(), fence, backoff }
}

/// Host `h`'s n-th id.
fn draws(h: u8) -> Draw {
    let n = Arc::new(AtomicU64::new(0));
    Arc::new(move || {
        let mut bytes = [h; 16];
        bytes[8..].copy_from_slice(&n.fetch_add(1, Ordering::SeqCst).to_be_bytes());
        bytes
    })
}

/// The id map's own host over this chain: one holder mints a key, and a second, with a stale fold, finds the first's
/// id on the chain rather than minting another; after a restart the fold read back answers it. The chain a product
/// adopts behaves as the host's rows' in-memory one does.
#[tokio::test]
async fn the_id_maps_host_mints_one_id_per_key_over_the_log() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let clock = ManualClock::new();
    let chain: Arc<dyn MapChain> = Arc::new(LogMapChain::open(dir.path(), clock.clock()).expect("opened").0);
    let first = IdMaps::new(Arc::clone(&chain), clock.clock(), policy(1), draws(1), &[], 0);
    let second = IdMaps::new(Arc::clone(&chain), clock.clock(), policy(1), draws(2), &[], 0);
    let minted = first.mint("slack.com", "C1", "b1", BOUND).await;
    let Minted::Id(id) = minted else { panic!("no id: {minted:?}") };
    assert_eq!(second.mint("slack.com", "C1", "b1", BOUND).await, Minted::Id(id.clone()), "the first's id stands");
    let (records, _, tail) = match chain.since(0, BOUND).await {
        Since::Read { records, through, tail } => (records, through, tail),
        other @ (Since::Unclear | Since::Refused { .. }) => panic!("the log didn't read: {other:?}"),
    };
    assert_eq!(tail, 1, "one Mapped on the chain, never a second id");
    let resumed = IdMaps::new(chain, clock.clock(), policy(1), draws(3), &records, tail);
    assert_eq!(resumed.id_of("slack.com", "C1"), Some(id));
}

/// An entry on the stream that reads but isn't an id map record is a broken chain: the next append is refused by name,
/// never taken as unclear and tried again forever (E's [read-fault-is-not-refused]: only a read the disk failed is
/// unclear). Red with every tail fault answered Unclear.
#[tokio::test]
async fn a_broken_tail_refuses_the_append_by_name() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let chain = open(dir.path());
    let foreign = encode("another.kind", "{}").expect("encoded");
    chain
        .log
        .with(move |log| log.append_stream_expecting(STREAM, &[foreign.as_slice()], Append::default(), Some(0)).is_ok())
        .await
        .expect("the owner answers")
        .then_some(())
        .expect("the foreign entry landed");
    match chain.append(&mapped("tracker:a", "C1"), 1, 1, BOUND).await {
        Appended::Refused { why } => assert!(why.starts_with("idmap: the record at 0"), "{why}"),
        other @ (Appended::Recorded { .. } | Appended::Moved { .. } | Appended::Fenced | Appended::Unclear) => {
            panic!("a broken chain is refused by name: {other:?}")
        }
    }
}

/// A record past the read's seq that isn't the id map's is a broken chain: the read says so by name, and a mint over
/// it answers NotYet naming it, never reading again until its bound (M's [since-says-a-broken-record]). Red with the
/// broken record read as unclear: the mint backs off and reads until its bound passes.
#[tokio::test]
async fn a_broken_record_is_said_by_the_read_and_the_mint() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let clock = ManualClock::new();
    let chain = LogMapChain::open(dir.path(), clock.clock()).expect("opened").0;
    let foreign = encode("another.kind", "{}").expect("encoded");
    chain
        .log
        .with(move |log| log.append_stream_expecting(STREAM, &[foreign.as_slice()], Append::default(), Some(0)).is_ok())
        .await
        .expect("the owner answers")
        .then_some(())
        .expect("the foreign entry landed");
    match chain.since(0, BOUND).await {
        Since::Refused { why } => assert!(why.starts_with("idmap: the record at 0"), "{why}"),
        other @ (Since::Read { .. } | Since::Unclear) => panic!("a broken chain is said by name: {other:?}"),
    }
    let maps = IdMaps::new(Arc::new(chain), clock.clock(), policy(1), draws(1), &[], 0);
    match maps.mint("slack.com", "C1", "b1", BOUND).await {
        Minted::NotYet { why } => assert!(why.starts_with("the chain is broken: idmap: the record at 0"), "{why}"),
        Minted::Id(id) => panic!("no id over a broken chain: {id}"),
    }
}
