//! The call host's rows: a scripted adapter, every bound on a ManualClock driven by `run_until`, never a sleep. The
//! machine's own transitions are proven in anemnez-connector; these prove the host runs it as the machine says: a
//! write fenced by its intent before it leaves, a silent send settled by read-back at its bound, the fence asked again
//! before every send, an unclear write left unanswered on the chain, and a read with no intent.

use std::collections::VecDeque;
use std::sync::Mutex;

use anemnez_clock::{Backoff, Host, ManualClock};
use anemnez_connector::call::{CallPolicy, Kind, Landed, Marker, ReadBack, Refused, Request, WriteKind};

use super::*;

const SEC: Duration = Duration::from_secs(1);
const AGORA: Duration = Duration::from_secs(120);
/// Real time a row may take before it fails as stuck.
const STUCK: Duration = Duration::from_secs(10);

fn policy() -> CallPolicy {
    CallPolicy {
        bound: SEC * 10,
        attempts: 2,
        margin: SEC,
        min_bound: SEC * 2,
        bound_secs: SEC * 30,
        backoff: Backoff { initial: SEC, factor: 2, max: SEC * 8, jitter_permille: 0 },
    }
}

fn write() -> Kind {
    Kind::Write(WriteKind {
        marker: Marker::Declared("metadata".into()),
        read_back: ReadBack::Lagging { settle: SEC * 2 },
    })
}

fn call(clock: &ManualClock, kind: Kind, within: Duration) -> Call {
    let request =
        Request { kind, idempotency_key: None, policy: policy(), total_until: clock.clock().now_host() + within };
    Call::new(request, AGORA).expect("nested bounds")
}

/// The scripted adapter: each send and read-back answers the next of its script (none: it never answers), and what was
/// asked is kept in order.
struct Scripted {
    fence: Mutex<Option<Host>>,
    sends: Mutex<VecDeque<Option<Sent>>>,
    reads: Mutex<VecDeque<Option<Found>>>,
    intent: Result<(), String>,
    /// Each send takes the lease away after it: the next send must ask the fence again.
    lose_lease_on_send: bool,
    asked: Mutex<Vec<String>>,
}

impl Scripted {
    fn new(clock: &ManualClock, sends: Vec<Option<Sent>>, reads: Vec<Option<Found>>) -> Scripted {
        Scripted {
            fence: Mutex::new(Some(clock.clock().now_host() + SEC * 600)),
            sends: Mutex::new(sends.into()),
            reads: Mutex::new(reads.into()),
            intent: Ok(()),
            lose_lease_on_send: false,
            asked: Mutex::new(Vec::new()),
        }
    }

    fn ask(&self, what: String) {
        self.asked.lock().expect("the log").push(what);
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().expect("the log").clone()
    }
}

async fn answer_or_never<T>(next: Option<Option<T>>) -> T {
    match next.flatten() {
        Some(answer) => answer,
        None => std::future::pending().await,
    }
}

impl Calls for Scripted {
    fn fence(&self) -> Option<Host> {
        *self.fence.lock().expect("the fence")
    }

    fn append_intent(&self, supersedes: bool) -> Boxed<'_, Result<(), String>> {
        self.ask(format!("intent supersedes={supersedes}"));
        let answer = self.intent.clone();
        Box::pin(async move { answer })
    }

    fn send(&self, _bound: Duration, _idempotency_key: Option<String>) -> Boxed<'_, Sent> {
        self.ask("send".into());
        if self.lose_lease_on_send {
            *self.fence.lock().expect("the fence") = None;
        }
        let next = self.sends.lock().expect("the script").pop_front();
        Box::pin(answer_or_never(next))
    }

    fn read_back(&self, _bound: Duration) -> Boxed<'_, Found> {
        self.ask("read back".into());
        let next = self.reads.lock().expect("the script").pop_front();
        Box::pin(answer_or_never(next))
    }

    fn append_outcome<'a>(&'a self, outcome: &'a Settled) -> Boxed<'a, Result<(), String>> {
        self.ask(format!("outcome {outcome:?}"));
        Box::pin(async { Ok(()) })
    }
}

async fn settle(clock: &ManualClock, call: Call, calls: &Scripted) -> Settled {
    let running = clock.clock();
    let (settled, _) = clock.run_until(run(call, calls, &running), STUCK).await.expect("the call settles");
    settled
}

#[tokio::test]
async fn a_write_is_fenced_by_its_intent_then_sent_and_its_outcome_said_once() {
    let clock = ManualClock::new();
    let calls = Scripted::new(&clock, vec![Some(Sent::Answered(Answer::Ok))], vec![]);
    let settled = settle(&clock, call(&clock, write(), SEC * 25), &calls).await;
    assert_eq!(settled, Settled::Done(Landed::Answered));
    assert_eq!(calls.asked(), ["intent supersedes=false", "send", "outcome Done(Answered)"]);
}

#[tokio::test]
async fn a_refused_intent_never_sends() {
    let clock = ManualClock::new();
    let mut calls = Scripted::new(&clock, vec![Some(Sent::Answered(Answer::Ok))], vec![]);
    calls.intent = Err("another holder's term".into());
    let settled = settle(&clock, call(&clock, write(), SEC * 25), &calls).await;
    assert_eq!(settled, Settled::Refused(Refused::Deposed { why: "another holder's term".into() }));
    assert!(!calls.asked().contains(&"send".to_owned()), "{:?}", calls.asked());
}

#[tokio::test]
async fn a_send_that_never_answers_is_unclear_at_its_bound_and_settled_by_read_back() {
    let clock = ManualClock::new();
    let calls = Scripted::new(&clock, vec![None], vec![Some(Found::Ours)]);
    let started = clock.clock().now_host();
    let settled = settle(&clock, call(&clock, write(), SEC * 25), &calls).await;
    assert_eq!(settled, Settled::Done(Landed::ReadBack));
    assert_eq!(calls.asked(), ["intent supersedes=false", "send", "read back", "outcome Done(ReadBack)"]);
    // The read-back went at the send's bound, never earlier: the silence was the machine's to call.
    assert_eq!(clock.clock().now_host().saturating_since(started), policy().bound);
}

#[tokio::test]
async fn the_fence_is_asked_again_before_every_send() {
    let clock = ManualClock::new();
    let mut calls = Scripted::new(&clock, vec![Some(Sent::NotSent("connection refused".into()))], vec![]);
    calls.lose_lease_on_send = true;
    let settled = settle(&clock, call(&clock, write(), SEC * 25), &calls).await;
    assert_eq!(settled, Settled::Refused(Refused::NotLeading));
    assert_eq!(calls.asked().iter().filter(|a| *a == "send").count(), 1, "{:?}", calls.asked());
}

#[tokio::test]
async fn an_unclear_write_past_its_bound_leaves_its_intent_unanswered() {
    let clock = ManualClock::new();
    let calls = Scripted::new(&clock, vec![None], vec![None, None, None, None]);
    let settled = settle(&clock, call(&clock, write(), SEC * 25), &calls).await;
    assert!(matches!(settled, Settled::Refused(Refused::PastBound { .. })), "{settled:?}");
    // It may have landed: no outcome is written, so the next settle reads it back.
    assert!(calls.asked().iter().all(|a| !a.starts_with("outcome")), "{:?}", calls.asked());
}

#[tokio::test]
async fn a_read_writes_no_intent_and_one_outcome() {
    let clock = ManualClock::new();
    let calls = Scripted::new(&clock, vec![Some(Sent::Answered(Answer::Ok))], vec![]);
    *calls.fence.lock().expect("the fence") = None;
    let settled = settle(&clock, call(&clock, Kind::Read, SEC * 25), &calls).await;
    assert_eq!(settled, Settled::Done(Landed::Answered));
    assert_eq!(calls.asked(), ["send", "outcome Done(Answered)"]);
}
