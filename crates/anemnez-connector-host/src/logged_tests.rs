//! The seam's rows: a scripted wire over a real calls log in a temp dir, every time on a ManualClock. The intent is
//! written only under a lead and once per key; a recovery keeps the first intent's time and asks the adapter first;
//! the outcome is the adapter's reading, written once; and the call host runs a write through it to a settled record.

use std::sync::Mutex;

use anemnez_clock::{Backoff, ManualClock};
use anemnez_connector::call::{Answer, Call, CallPolicy, Kind, Landed, Marker, ReadBack, Request, WriteKind};
use serde::{Deserialize, Serialize};

use super::*;

const SEC: Duration = Duration::from_secs(1);

/// An adapter's intent body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Comment {
    pr: u64,
    text: String,
}

/// What it came to: the made id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Made {
    id: Option<u64>,
}

/// A wire that answers as the row sets it, and remembers where each read-back looked from.
struct Scripted {
    clock: Clock,
    leads: bool,
    regate: Result<(), String>,
    sent: Sent,
    found: Found,
    looked_from: Mutex<Vec<i64>>,
}

impl Scripted {
    fn new(clock: &ManualClock) -> Scripted {
        Scripted {
            clock: clock.clock(),
            leads: true,
            regate: Ok(()),
            sent: Sent::Answered(Answer::Ok),
            found: Found::Ours,
            looked_from: Mutex::new(Vec::new()),
        }
    }
}

impl Wire<Made> for Scripted {
    fn lead(&self) -> Option<Lead> {
        self.leads.then(|| Lead { until: self.clock.now_host() + SEC * 60, term: 7 })
    }

    fn send(&self, _bound: Duration, _key: Option<String>) -> Boxed<'_, Sent> {
        let sent = self.sent.clone();
        Box::pin(async move { sent })
    }

    fn read_back(&self, _bound: Duration, since_ms: i64) -> Boxed<'_, Found> {
        self.looked_from.lock().expect("looked").push(since_ms);
        let found = self.found.clone();
        Box::pin(async move { found })
    }

    fn outcome_of(&self, settled: &Settled) -> Outcome<Made> {
        match settled {
            Settled::Done(_) => Outcome::Sent(Made { id: Some(42) }),
            Settled::Refused(why) => Outcome::Refused { why: format!("{why:?}"), fix: "ask again".into() },
        }
    }

    fn regate(&self) -> Boxed<'_, Result<(), String>> {
        let regate = self.regate.clone();
        Box::pin(async move { regate })
    }
}

type Log = CallsLog<Comment, Made>;

fn log(dir: &std::path::Path, clock: &ManualClock) -> Log {
    Log::open(dir, "github.call", clock.clock()).expect("opened").0
}

fn logged(wire: Scripted, log: &Log, clock: &ManualClock) -> Logged<Scripted, Comment, Made> {
    let body = Comment { pr: 7, text: "hello".into() };
    Logged::new(wire, log.clone(), "one-ybor/c-1".into(), "POST /issues/7/comments".into(), body, clock.clock())
}

#[tokio::test]
async fn nothing_is_written_without_a_lead() {
    let (dir, clock) = (tempfile::tempdir().expect("a temp dir"), ManualClock::new());
    let log = log(dir.path(), &clock);
    let call = logged(Scripted { leads: false, ..Scripted::new(&clock) }, &log, &clock);
    let refused = call.append_intent(false).await.expect_err("refused");
    assert!(refused.contains("doesn't lead"), "{refused}");
    assert_eq!(log.stands(call.key()).await.expect("read"), Stands::Unknown);
    assert_eq!(Calls::fence(&call), None);
}

#[tokio::test]
async fn the_intent_is_written_under_the_terms_lead_once_per_key() {
    let (dir, clock) = (tempfile::tempdir().expect("a temp dir"), ManualClock::new());
    let log = log(dir.path(), &clock);
    let call = logged(Scripted::new(&clock), &log, &clock).granted("g-1".into());
    call.append_intent(false).await.expect("written");
    let Stands::Unanswered(intent) = log.stands(call.key()).await.expect("read") else { panic!("unanswered") };
    assert_eq!(
        (intent.term, intent.method.as_str(), intent.grant.as_deref()),
        (7, "POST /issues/7/comments", Some("g-1"))
    );
    assert_eq!(intent.body, Comment { pr: 7, text: "hello".into() });
    assert_eq!(call.written_ms(), Some(intent.wall_ms));
    let other = Comment { pr: 7, text: "something else".into() };
    let another = Logged::new(
        Scripted::new(&clock),
        log.clone(),
        call.key().into(),
        "POST /issues/7/comments".into(),
        other,
        clock.clock(),
    );
    let refused = another.append_intent(false).await.expect_err("another call at the key is refused");
    assert!(refused.contains("already a call"), "{refused}");
}

/// E's should [intent-already-ours]: an intent append that went unanswered but landed, asked again, finds our own
/// bytes: it is written (rule 5), from the time it was, never refused as another call.
#[tokio::test]
async fn our_own_intent_asked_again_is_written() {
    let (dir, clock) = (tempfile::tempdir().expect("a temp dir"), ManualClock::new());
    let log = log(dir.path(), &clock);
    let first = logged(Scripted::new(&clock), &log, &clock);
    first.append_intent(false).await.expect("written");
    let at = first.written_ms().expect("written");
    clock.advance(SEC * 5).await;
    let retried = logged(Scripted::new(&clock), &log, &clock);
    retried.append_intent(false).await.expect("our own bytes: it landed");
    assert_eq!(retried.written_ms(), Some(at), "from when it was written");
}

#[tokio::test]
async fn a_recovery_keeps_the_first_intents_time_and_asks_the_adapter_first() {
    let (dir, clock) = (tempfile::tempdir().expect("a temp dir"), ManualClock::new());
    let log = log(dir.path(), &clock);
    let first = logged(Scripted::new(&clock), &log, &clock);
    first.append_intent(false).await.expect("written");
    let at = first.written_ms().expect("written");
    clock.advance(SEC * 90).await;
    let withdrawn = logged(Scripted { regate: Err("consent withdrawn".into()), ..Scripted::new(&clock) }, &log, &clock);
    assert_eq!(withdrawn.append_intent(true).await, Err("consent withdrawn".into()));
    assert!(matches!(log.stands(first.key()).await.expect("read"), Stands::Unanswered(i) if !i.supersedes));
    let recovered = logged(Scripted::new(&clock), &log, &clock);
    recovered.append_intent(true).await.expect("superseded");
    let Stands::Unanswered(intent) = log.stands(first.key()).await.expect("read") else { panic!("unanswered") };
    assert!(intent.supersedes);
    assert_eq!(intent.wall_ms, at, "the read-back looks from before the send that may have landed");
    assert_eq!(recovered.written_ms(), Some(at));
}

#[tokio::test]
async fn the_outcome_is_the_adapters_reading_written_once() {
    let (dir, clock) = (tempfile::tempdir().expect("a temp dir"), ManualClock::new());
    let log = log(dir.path(), &clock);
    let call = logged(Scripted::new(&clock), &log, &clock);
    call.append_intent(false).await.expect("written");
    call.append_outcome(&Settled::Done(Landed::Answered)).await.expect("settled");
    assert!(matches!(
        log.stands(call.key()).await.expect("read"),
        Stands::Settled(_, Outcome::Sent(Made { id: Some(42) }))
    ));
    assert!(call.append_outcome(&Settled::Done(Landed::Answered)).await.is_err(), "settled once");
}

fn write_request(clock: &ManualClock) -> Request {
    let policy = CallPolicy {
        bound: SEC * 10,
        attempts: 2,
        margin: SEC,
        min_bound: SEC * 2,
        bound_secs: SEC * 30,
        backoff: Backoff { initial: SEC, factor: 2, max: SEC * 8, jitter_permille: 0 },
    };
    let kind = Kind::Write(WriteKind {
        marker: Marker::Declared("marker".into()),
        read_back: ReadBack::Lagging { settle: SEC * 2 },
    });
    Request { kind, idempotency_key: None, policy, total_until: clock.clock().now_host() + SEC * 30 }
}

fn write_call(clock: &ManualClock) -> Call {
    Call::new(write_request(clock), SEC * 120).expect("nested bounds")
}

/// The call host runs a write through the seam: its intent on the log before it leaves, the vendor's answer settled,
/// and the outcome on the log under that intent.
#[tokio::test]
async fn the_call_host_runs_a_write_to_a_settled_record() {
    let (dir, clock) = (tempfile::tempdir().expect("a temp dir"), ManualClock::new());
    let log = log(dir.path(), &clock);
    let call = logged(Scripted::new(&clock), &log, &clock);
    let settled = crate::call_host::run(write_call(&clock), &call, &clock.clock()).await;
    assert!(matches!(settled, Settled::Done(_)), "{settled:?}");
    assert!(matches!(
        log.stands(call.key()).await.expect("read"),
        Stands::Settled(i, Outcome::Sent(Made { id: Some(42) })) if i.term == 7
    ));
}

/// A send lost on the wire is settled by its read-back, which looks from when the intent was written.
#[tokio::test]
async fn a_lost_send_is_read_back_from_the_intents_time() {
    let (dir, clock) = (tempfile::tempdir().expect("a temp dir"), ManualClock::new());
    let log = log(dir.path(), &clock);
    let wire = Scripted { sent: Sent::Lost("reset mid-reply".into()), ..Scripted::new(&clock) };
    let call = logged(wire, &log, &clock);
    let settled = crate::call_host::run(write_call(&clock), &call, &clock.clock()).await;
    assert_eq!(settled, Settled::Done(Landed::ReadBack));
    let looked = call.wire().looked_from.lock().expect("looked").clone();
    assert_eq!(looked, vec![call.written_ms().expect("written")], "read back once, from the intent's time");
}

/// E's must [recovery-reads-back-from-the-first-intent]: a recovered call reads back before any intent is written in
/// this process, so it looks from the unanswered intent the log keeps, never from now: a send that landed before the
/// crash is found, and never sent twice.
#[tokio::test]
async fn a_recovered_call_reads_back_from_the_first_intent() {
    let (dir, clock) = (tempfile::tempdir().expect("a temp dir"), ManualClock::new());
    let log = log(dir.path(), &clock);
    let crashed = logged(Scripted::new(&clock), &log, &clock);
    crashed.append_intent(false).await.expect("written");
    let at = crashed.written_ms().expect("written");
    clock.advance(SEC * 600).await;
    let recovering = logged(Scripted::new(&clock), &log, &clock);
    let request = Request { total_until: clock.clock().now_host() + SEC * 30, ..write_request(&clock) };
    let call = Call::recover(request, SEC * 120, clock.clock().now_host(), anemnez_connector::call::Stamped::Elsewhere)
        .expect("a write");
    let settled = crate::call_host::run(call, &recovering, &clock.clock()).await;
    assert_eq!(settled, Settled::Done(Landed::ReadBack), "the send that landed is found");
    let looked = recovering.wire().looked_from.lock().expect("looked").clone();
    assert_eq!(looked.first(), Some(&at), "looked from the first intent, not from now");
}

/// With no intent on the log, a read-back can't say where to look from: unclear, never a guess.
#[tokio::test]
async fn a_read_back_with_no_intent_is_unclear() {
    let (dir, clock) = (tempfile::tempdir().expect("a temp dir"), ManualClock::new());
    let log = log(dir.path(), &clock);
    let call = logged(Scripted::new(&clock), &log, &clock);
    assert_eq!(Calls::read_back(&call, SEC).await, Found::Unclear);
    assert!(call.wire().looked_from.lock().expect("looked").is_empty(), "the vendor is never asked");
}
