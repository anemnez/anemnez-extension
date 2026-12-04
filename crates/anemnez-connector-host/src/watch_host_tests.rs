//! The watch's host over a scripted vendor and a chain that judges each append by its tail and fence. ManualClock,
//! never a sleep. The machine's own transitions are proven in anemnez-connector; these prove the host runs them.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anemnez_clock::{Backoff, ManualClock};

use super::*;

#[derive(Clone, Debug)]
enum Says {
    Changed(&'static [u8]),
    Hang,
}

#[derive(Default)]
struct Vendor {
    script: Mutex<VecDeque<Says>>,
    marks: Mutex<Vec<Vec<u8>>>,
}

impl Poll for Vendor {
    fn ask<'a>(&'a self, mark: &'a [u8], _bound: Duration) -> Answer<'a, Asked> {
        Box::pin(async move {
            self.marks.lock().expect("the vendor").push(mark.to_vec());
            let says = self.script.lock().expect("the vendor").pop_front();
            match says {
                Some(Says::Changed(bytes)) => {
                    Asked::Answered { changed: true, poll_interval: None, record: bytes.to_vec(), signal: None }
                }
                Some(Says::Hang) => std::future::pending().await,
                None => Asked::Answered { changed: false, poll_interval: None, record: Vec::new(), signal: None },
            }
        })
    }
}

#[derive(Clone, Copy, Debug)]
enum Then {
    Plain,
    LandedUnclear,
    Hang,
}

/// One entry on the chain: its fence, this watch's record number (none for another product's record), its bytes.
type Entry = (u64, Option<u64>, Vec<u8>);

struct Ledger {
    fence: u64,
    entries: Mutex<Vec<Entry>>,
    script: Mutex<VecDeque<Then>>,
    /// Each append's `at`.
    ats: Mutex<Vec<u64>>,
}

impl Ledger {
    fn new(fence: u64) -> Arc<Ledger> {
        Arc::new(Ledger { fence, entries: Mutex::default(), script: Mutex::default(), ats: Mutex::default() })
    }
}

impl Registry for Ledger {
    fn append<'a>(
        &'a self,
        record: u64,
        bytes: &'a [u8],
        at: u64,
        fence: u64,
        _bound: Duration,
    ) -> Answer<'a, Appended> {
        Box::pin(async move {
            self.ats.lock().expect("the ledger").push(at);
            let then = self.script.lock().expect("the ledger").pop_front().unwrap_or(Then::Plain);
            if let Then::Hang = then {
                return std::future::pending().await;
            }
            let judged = {
                let mut entries = self.entries.lock().expect("the ledger");
                if entries.iter().any(|(f, ..)| *f > fence) {
                    Appended::Fenced
                } else if entries.len() as u64 != at {
                    Appended::Moved { tail: entries.len() as u64 }
                } else {
                    entries.push((fence, Some(record), bytes.to_vec()));
                    Appended::Recorded { seq: entries.len() as u64 }
                }
            };
            match then {
                Then::LandedUnclear => Appended::Unclear,
                Then::Plain | Then::Hang => judged,
            }
        })
    }

    fn tail(&self, record: u64, _bound: Duration) -> Answer<'_, (Chain, u64)> {
        Box::pin(async move {
            let entries = self.entries.lock().expect("the ledger");
            let tail = entries.len() as u64;
            if entries.iter().any(|(f, ..)| *f > self.fence) {
                return (Chain::Theirs { named: "a newer holder".into() }, tail);
            }
            let ours = entries.iter().any(|(_, r, _)| *r == Some(record));
            (if ours { Chain::Ours } else { Chain::Absent }, tail)
        })
    }
}

struct Open;

impl Gates for Open {
    fn gate(&self, _now: Host) -> Gate {
        Gate::Go
    }
    fn answered(&self, _now: Host, _signal: &Signal) {}
}

const PERIOD: Duration = Duration::from_secs(60);
const BOUND: Duration = Duration::from_secs(10);

fn policy() -> WatchPolicy {
    WatchPolicy {
        period: PERIOD,
        bound: BOUND,
        backoff: Backoff {
            initial: Duration::from_secs(1),
            factor: 2,
            max: Duration::from_secs(30),
            jitter_permille: 0,
        },
        said_after: 3,
    }
}

struct Rig {
    clock: ManualClock,
    vendor: Arc<Vendor>,
    ledger: Arc<Ledger>,
    host: WatchHost,
    facts: mpsc::UnboundedReceiver<Fact>,
}

fn rig(fence: u64, vendor: Vendor, ledger: &Arc<Ledger>, resumed: Resumed) -> Rig {
    let clock = ManualClock::new();
    let vendor = Arc::new(vendor);
    let seams =
        Seams { poll: vendor.clone(), registry: ledger.clone(), gates: Arc::new(Open), clock: clock.clock(), fence };
    let (host, facts) = WatchHost::start(policy(), resumed, seams);
    Rig { clock, vendor, ledger: ledger.clone(), host, facts }
}

fn says(script: &[Says]) -> Vendor {
    Vendor { script: Mutex::new(script.iter().cloned().collect()), marks: Mutex::default() }
}

impl Rig {
    async fn advance(&self, by: Duration) {
        self.clock.settle().await;
        self.clock.advance(by).await;
        self.clock.settle().await;
    }

    fn asks(&self) -> usize {
        self.vendor.marks.lock().expect("the vendor").len()
    }

    fn facts(&mut self) -> Vec<Fact> {
        std::iter::from_fn(|| self.facts.try_recv().ok()).collect()
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_fact_reaches_the_product_only_once_it_is_on_the_chain() {
    let ledger = Ledger::new(1);
    ledger.script.lock().expect("the ledger").push_back(Then::Hang);
    let mut rig = rig(1, says(&[Says::Changed(b"f1")]), &ledger, Resumed::default());
    rig.advance(Duration::ZERO).await;
    assert_eq!(rig.asks(), 1);
    assert_eq!(rig.facts(), vec![], "the append hangs: nothing is handed on");
    rig.advance(BOUND).await;
    rig.advance(Duration::from_secs(1)).await;
    assert_eq!(
        rig.facts(),
        vec![Fact { record: 1, bytes: b"f1".to_vec() }],
        "read Absent, appended again, then handed on"
    );
    assert_eq!(rig.asks(), 1, "the vendor is never asked again for facts in hand");
    assert_eq!(rig.ledger.entries.lock().expect("the ledger").len(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn an_unclear_append_that_landed_is_handed_on_once() {
    let ledger = Ledger::new(1);
    ledger.script.lock().expect("the ledger").push_back(Then::LandedUnclear);
    let mut rig = rig(1, says(&[Says::Changed(b"f1")]), &ledger, Resumed::default());
    rig.advance(Duration::ZERO).await;
    assert_eq!(rig.facts(), vec![Fact { record: 1, bytes: b"f1".to_vec() }]);
    assert_eq!(rig.ledger.ats.lock().expect("the ledger").len(), 1, "read as Ours, never appended twice");
}

#[tokio::test(flavor = "current_thread")]
async fn a_deposed_holder_stops_and_hands_on_nothing() {
    let ledger = Ledger::new(1);
    ledger.entries.lock().expect("the ledger").push((2, None, b"the new holder's".to_vec()));
    let mut rig =
        rig(1, says(&[Says::Changed(b"f1"), Says::Changed(b"f2")]), &ledger, Resumed { at: 1, ..Resumed::default() });
    rig.advance(Duration::ZERO).await;
    let seen = rig.host.seen().borrow().clone();
    assert!(matches!(seen.state, State::Stopped { .. }), "{seen:?}");
    assert!(seen.said.newest.iter().any(|s| s.starts_with("stopped: deposed")), "{seen:?}");
    rig.advance(PERIOD * 10).await;
    assert_eq!(rig.facts(), vec![]);
    assert_eq!(rig.asks(), 1, "a stopped watch asks no more");
}

#[tokio::test(flavor = "current_thread")]
async fn the_next_ask_carries_the_last_records_mark() {
    let ledger = Ledger::new(1);
    let mut rig = rig(1, says(&[Says::Changed(b"m1"), Says::Changed(b"m2")]), &ledger, Resumed::default());
    rig.advance(Duration::ZERO).await;
    rig.advance(PERIOD).await;
    assert_eq!(rig.facts().len(), 2);
    assert_eq!(*rig.vendor.marks.lock().expect("the vendor"), vec![Vec::new(), b"m1".to_vec()]);
}

#[tokio::test(flavor = "current_thread")]
async fn a_moved_tail_appends_again_at_the_new_tail() {
    let ledger = Ledger::new(1);
    ledger.entries.lock().expect("the ledger").push((1, None, b"another product's".to_vec()));
    let mut rig = rig(1, says(&[Says::Changed(b"f1")]), &ledger, Resumed::default());
    rig.advance(Duration::ZERO).await;
    assert_eq!(rig.facts(), vec![], "refused at 0, read Absent: waits on Backoff");
    rig.advance(Duration::from_secs(1)).await;
    assert_eq!(rig.facts(), vec![Fact { record: 1, bytes: b"f1".to_vec() }]);
    assert_eq!(*rig.ledger.ats.lock().expect("the ledger"), vec![0, 1], "the second append went at the tail it read");
}

#[tokio::test(flavor = "current_thread")]
async fn a_hung_vendor_is_given_up_at_inner_of_the_bound() {
    let ledger = Ledger::new(1);
    let rig = rig(1, says(&[Says::Hang]), &ledger, Resumed::default());
    rig.advance(Duration::ZERO).await;
    rig.advance(inner(BOUND)).await;
    let seen = rig.host.seen().borrow().clone();
    assert!(matches!(seen.state, State::Idle { .. }), "the host's answer came before the machine's bound: {seen:?}");
    rig.advance(PERIOD).await;
    assert_eq!(rig.asks(), 2, "asked again after its wait");
}
