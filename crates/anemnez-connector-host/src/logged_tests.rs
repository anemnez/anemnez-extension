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
    let (_dir, _clock, _log, first, at) = written_then(SEC * 5).await;
    first.append_intent(false).await.expect("our own bytes: it landed");
    assert_eq!(first.written_ms(), Some(at), "from when it was written");
}

/// A later call of a key whose first call is gone unanswered is never that call's own append, though its body and
/// term are the same: it is refused, and what the first left unanswered is recovery's (T, direct m/1, 12-14). Red
/// with `same_call` alone.
#[tokio::test]
async fn a_later_call_of_an_unanswered_key_is_refused_recovery_settles_it() {
    let (_dir, clock, log, first, _at) = written_then(SEC * 5).await;
    drop(first);
    let later = logged(Scripted::new(&clock), &log, &clock);
    let refused = later.append_intent(false).await.expect_err("never ours");
    assert!(refused.contains("is already a call"), "{refused}");
    // Asked again, it is still refused: a refused ask is never its own append (E's must
    // [a-refused-ask-is-not-its-own-append]).
    let again = later.append_intent(false).await.expect_err("still never ours");
    assert!(again.contains("is already a call"), "{again}");
    assert_eq!(later.written_ms(), None, "nothing written, so it never sends");
}

/// An append the log didn't answer may still land, so its call keeps the key until it goes: no other call here writes
/// between it and its own ask again (E's should [an-unclear-append-keeps-its-key]). A closed log's error stands in for
/// an unanswered one: both reach the call as the log's own error.
#[tokio::test]
async fn an_append_the_log_did_not_answer_keeps_its_key() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let clock = ManualClock::new();
    let log = log(dir.path(), &clock);
    log.close().await;
    let first = logged(Scripted::new(&clock), &log, &clock);
    first.append_intent(false).await.expect_err("the log didn't answer");
    let second = logged(Scripted::new(&clock), &log, &clock);
    let refused = second.append_intent(false).await.expect_err("the first may have landed: it keeps the key");
    assert!(refused.contains("in flight here"), "{refused}");
    drop(first);
    let after = logged(Scripted::new(&clock), &log, &clock).append_intent(false).await.expect_err("still closed");
    assert!(!after.contains("in flight here"), "the first gone, the key is free: {after}");
}

#[tokio::test]
async fn a_recovery_keeps_the_first_intents_time_and_asks_the_adapter_first() {
    let (_dir, clock, log, first, at) = written_then(SEC * 90).await;
    let in_flight = logged(Scripted::new(&clock), &log, &clock);
    let refused =
        in_flight.append_intent(true).await.expect_err("the first is in flight here: never recovered under it");
    assert!(refused.contains("in flight here"), "{refused}");
    let key = first.key().to_owned();
    drop(first);
    let withdrawn = logged(Scripted { regate: Err("consent withdrawn".into()), ..Scripted::new(&clock) }, &log, &clock);
    assert_eq!(withdrawn.append_intent(true).await, Err("consent withdrawn".into()));
    assert!(matches!(log.stands(&key).await.expect("read"), Stands::Unanswered(i) if !i.supersedes));
    let recovered = logged(Scripted::new(&clock), &log, &clock);
    recovered.append_intent(true).await.expect("superseded");
    let Stands::Unanswered(intent) = log.stands(&key).await.expect("read") else { panic!("unanswered") };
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
    let (_dir, clock, log, crashed, at) = written_then(SEC * 600).await;
    drop(crashed);
    let recovering = logged(Scripted::new(&clock), &log, &clock).recovering();
    let request = Request { total_until: clock.clock().now_host() + SEC * 30, ..write_request(&clock) };
    let call = Call::recover(request, SEC * 120, clock.clock().now_host(), anemnez_connector::call::Stamped::Elsewhere)
        .expect("a write");
    let settled = crate::call_host::run(call, &recovering, &clock.clock()).await;
    assert_eq!(settled, Settled::Done(Landed::ReadBack), "the send that landed is found");
    let looked = recovering.wire().looked_from.lock().expect("looked").clone();
    assert_eq!(looked.first(), Some(&at), "looked from the first intent, not from now");
    // It recovers the intent, so it settles it, though it wrote none of its own.
    assert_eq!(recovering.written_ms(), None, "found by read-back, nothing resent");
    assert!(
        matches!(log.stands(recovering.key()).await.expect("read"), Stands::Settled(..)),
        "settled by its recovery"
    );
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

/// A first intent written on a fresh log, then the clock advanced by `after`: the log, the call that wrote it, and when.
async fn written_then(after: Duration) -> (tempfile::TempDir, ManualClock, Log, Logged<Scripted, Comment, Made>, i64) {
    let (dir, clock) = (tempfile::tempdir().expect("a temp dir"), ManualClock::new());
    let log = log(dir.path(), &clock);
    let first = logged(Scripted::new(&clock), &log, &clock);
    first.append_intent(false).await.expect("written");
    let at = first.written_ms().expect("written");
    clock.advance(after).await;
    (dir, clock, log, first, at)
}

/// A second call of one key while the first is in flight here is refused, never written as ours: with the same body
/// and term it would read as our own append landed and send again (T, direct m/1, 12-14). The first, asked again, is
/// still its own; once it settles and goes, the key is free. Red with `same_call` alone.
#[tokio::test]
async fn a_second_call_of_a_key_in_flight_here_is_refused_never_sent_again() {
    let (_dir, clock, log, first, _at) = written_then(Duration::ZERO).await;
    let second = logged(Scripted::new(&clock), &log, &clock);
    let refused = second.append_intent(false).await.expect_err("the same key, in flight here");
    assert!(refused.contains("in flight here"), "{refused}");
    assert_eq!(second.written_ms(), None, "nothing written for the second, so it never sends");
    first.append_intent(false).await.expect("the first, asked again, is its own append");
    first.append_outcome(&Settled::Done(Landed::Answered)).await.expect("settled");
    drop(first);
    let third = logged(Scripted::new(&clock), &log, &clock);
    let after = third.append_intent(false).await.expect_err("settled: the key is a call, never sent again");
    assert!(after.contains("is already a call"), "{after}");
}

/// An unanswered intent is this call's own append only by value: asked before, at the time it carries. Another call's of
/// the same body, term and grant, written earlier, is never ours, though this call's own first ask went unanswered
/// (E's should [ours-is-the-intent-we-asked-for], m/94455). Red with "asked before" alone.
#[test]
fn an_unanswered_intent_is_ours_only_by_its_time() {
    let ours = Intent {
        method: "POST /issues/7/comments".into(),
        body: Comment { pr: 7, text: "hello".into() },
        term: 7,
        wall_ms: 2_000,
        supersedes: false,
        grant: None,
    };
    let earlier = Intent { wall_ms: 1_000, ..ours.clone() };
    assert!(!own_append(None, &ours, &ours), "never asked, never ours");
    assert!(own_append(Some(2_000), &ours, &ours), "our own ask, landed");
    assert!(!own_append(Some(2_000), &earlier, &ours), "an earlier call's intent of the same body and term");
    let recovered = Intent { supersedes: true, ..ours.clone() };
    assert!(!own_append(Some(2_000), &recovered, &ours), "a recovery's, never a first append");
}

/// A call refused its key never settles that key: the call host settles a refused intent with an outcome, and written
/// under another call's unanswered intent it would close a send that may have landed, as refused. Here the second call
/// runs through the call host while the first is in flight here: the first's intent stays unanswered, and the first then
/// settles it with what it came to. Red with `append_outcome` settling what its call never wrote.
#[tokio::test]
async fn a_call_refused_its_key_never_settles_anothers_intent() {
    let (_dir, clock, log, first, _at) = written_then(Duration::ZERO).await;
    let second = logged(Scripted::new(&clock), &log, &clock);
    let settled = crate::call_host::run(write_call(&clock), &second, &clock.clock()).await;
    assert!(matches!(settled, Settled::Refused(_)), "{settled:?}");
    assert!(
        matches!(log.stands(first.key()).await.expect("read"), Stands::Unanswered(_)),
        "the first's intent stays unanswered: nothing of the second's settled it"
    );
    first.append_outcome(&Settled::Done(Landed::Answered)).await.expect("the first settles its own");
}

/// A recovery claims its key as any call does: while a call of the key is in flight in this process, a recovery of it
/// is refused and settles nothing, and the intent is settled only by the call that wrote it (M's should
/// [a-recovery-claims-its-key], m/94657). Red with a recovery that never claims.
#[tokio::test]
async fn a_recovery_of_a_key_in_flight_here_is_refused_and_settles_nothing() {
    let (_dir, clock, log, first, _at) = written_then(SEC * 600).await;
    let recovering = logged(Scripted::new(&clock), &log, &clock).recovering();
    let request = Request { total_until: clock.clock().now_host() + SEC * 30, ..write_request(&clock) };
    let call = Call::recover(request, SEC * 120, clock.clock().now_host(), anemnez_connector::call::Stamped::Elsewhere)
        .expect("a write");
    // Its read-back is Unclear while the key is held here, so the machine backs off: the manual clock runs each timer.
    let handed = clock.clock();
    let run = crate::call_host::run(call, &recovering, &handed);
    let settled = clock.run_until(run, SEC * 600).await.expect("ended inside its bounds").0;
    assert!(!matches!(settled, Settled::Done(_)), "the first is in flight here: never the recovery's {settled:?}");
    assert!(recovering.wire().looked_from.lock().expect("looked").is_empty(), "the vendor is never asked");
    assert!(
        matches!(log.stands(first.key()).await.expect("read"), Stands::Unanswered(_)),
        "the first's intent stays unanswered: the recovery settled nothing"
    );
    first.append_outcome(&Settled::Done(Landed::Answered)).await.expect("the first settles its own");
}

/// A recovery's key is its own from its claim: refused by its own gate after its read-back finds nothing, it keeps the
/// key and settles the intent it recovers, refused, so no lead recovers it again (E's must
/// [a-refused-recovery-settles-its-key], m/94731). Red with a refusal letting a recovery's key go.
#[tokio::test]
async fn a_recovery_refused_its_resend_settles_the_intent_it_recovers() {
    let (_dir, clock, log, crashed, _at) = written_then(SEC * 600).await;
    drop(crashed);
    let wire = Scripted { regate: Err("consent withdrawn".into()), found: Found::Absent, ..Scripted::new(&clock) };
    let recovering = logged(wire, &log, &clock).recovering();
    let request = Request { total_until: clock.clock().now_host() + SEC * 30, ..write_request(&clock) };
    let call = Call::recover(request, SEC * 120, clock.clock().now_host(), anemnez_connector::call::Stamped::Elsewhere)
        .expect("a write");
    let handed = clock.clock();
    let run = crate::call_host::run(call, &recovering, &handed);
    let settled = clock.run_until(run, SEC * 600).await.expect("ended inside its bounds").0;
    assert!(matches!(settled, Settled::Refused(_)), "{settled:?}");
    assert!(matches!(log.stands(recovering.key()).await.expect("read"), Stands::Settled(..)), "settled, refused");
}

/// The call host tells the call it runs that it recovers (E's should [recover-says-it-once], m/94673): an adapter that
/// builds its recovery as a plain Logged, never naming `recovering()`, still settles the intent its read-back finds.
/// Red with the recovery said only by the adapter.
#[tokio::test]
async fn the_call_host_says_a_recovery_so_no_adapter_must_remember() {
    let (_dir, clock, log, crashed, _at) = written_then(SEC * 600).await;
    drop(crashed);
    let plain = logged(Scripted::new(&clock), &log, &clock);
    let request = Request { total_until: clock.clock().now_host() + SEC * 30, ..write_request(&clock) };
    let call = Call::recover(request, SEC * 120, clock.clock().now_host(), anemnez_connector::call::Stamped::Elsewhere)
        .expect("a write");
    let settled = crate::call_host::run(call, &plain, &clock.clock()).await;
    assert_eq!(settled, Settled::Done(Landed::ReadBack), "the send that landed is found");
    assert!(matches!(log.stands(plain.key()).await.expect("read"), Stands::Settled(..)), "settled by its recovery");
}
