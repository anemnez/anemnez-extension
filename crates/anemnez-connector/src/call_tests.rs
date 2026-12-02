//! One row per transition of CONNECTOR.md §1 and per must of D's (m/65006), each by value; then a walk of
//! event orders checking the invariants after every step.

use super::*;

const SEC: Duration = Duration::from_secs(1);
const AGORA: Duration = Duration::from_secs(120);

fn at_secs(secs: u64) -> Host {
    Host::from_wire_nanos(1_000_000_000_000 + secs * 1_000_000_000)
}

/// At `secs`, leading until `fence` seconds.
fn at(secs: u64, fence: Option<u64>) -> At {
    At { now: at_secs(secs), fence: fence.map(at_secs), jitter: 0 }
}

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

fn marked(read_back: ReadBack) -> Kind {
    Kind::Write(WriteKind { marker: Marker::Declared("anemnez-call trailer".into()), read_back })
}

fn request(kind: Kind) -> Request {
    Request { kind, idempotency_key: Some("call-1".into()), policy: policy(), total_until: at_secs(300) }
}

fn call(kind: Kind) -> Call {
    Call::new(request(kind), AGORA).expect("nested bounds")
}

const LEAD: Option<u64> = Some(1000);

/// A Write started, its intent appended, and sent at t=0.
fn sent_write(kind: Kind) -> Call {
    let mut c = call(kind);
    assert_eq!(c.step(at(0, LEAD), Event::Start), vec![Action::AppendIntent { supersedes: false }]);
    let actions = c.step(at(0, LEAD), Event::IntentAppended);
    assert_eq!(actions, vec![Action::Send { bound: SEC * 10, idempotency_key: Some("call-1".into()) }]);
    c
}

fn refused(c: &Call) -> Option<&Refused> {
    match c.state() {
        State::Settled(Settled::Refused(why)) => Some(why),
        State::Built
        | State::Intending { .. }
        | State::Waiting { .. }
        | State::Sent { .. }
        | State::Unclear { .. }
        | State::Reading { .. }
        | State::Settled(Settled::Done(_)) => None,
    }
}

// Building.

#[test]
fn bounds_must_nest_inside_the_method_and_agora() {
    let mut r = request(Kind::Read);
    r.policy.bound = SEC * 30;
    assert!(matches!(Call::new(r, AGORA), Err(BuildError::BoundsNotNested { .. })));
    let r = request(Kind::Read);
    assert!(matches!(Call::new(r, SEC * 30), Err(BuildError::BoundsNotNested { .. })));
}

// Reads.

#[test]
fn a_read_is_never_fenced_and_writes_no_intent() {
    let mut c = call(Kind::Read);
    assert_eq!(
        c.step(at(0, None), Event::Start),
        vec![Action::Send { bound: SEC * 10, idempotency_key: Some("call-1".into()) }]
    );
    let actions = c.step(at(1, None), Event::Answered(Answer::Ok));
    assert_eq!(actions, vec![Action::AppendOutcome { outcome: Settled::Done(Landed::Answered) }]);
}

#[test]
fn a_read_unanswered_retries_and_is_never_unclear() {
    let mut c = call(Kind::Read);
    c.step(at(0, None), Event::Start);
    c.step(at(10, None), Event::Tick);
    assert_eq!(c.state(), &State::Waiting { until: at_secs(11), then: Next::Send });
    c.step(at(11, None), Event::Tick);
    assert!(matches!(c.state(), State::Sent { .. }));
}

// The fences (D's musts on the extensions, INIT §5a must 2).

#[test]
fn a_write_appends_its_intent_before_it_sends() {
    let mut c = call(marked(ReadBack::Consistent));
    assert_eq!(c.step(at(0, LEAD), Event::Start), vec![Action::AppendIntent { supersedes: false }]);
    assert_eq!(c.state(), &State::Intending { then: Next::Send });
}

#[test]
fn a_refused_intent_is_deposed_and_never_sends() {
    let mut c = call(marked(ReadBack::Consistent));
    c.step(at(0, LEAD), Event::Start);
    let actions = c.step(at(0, LEAD), Event::IntentRefused { why: "term 7 is behind 8".into() });
    assert!(!actions.iter().any(|a| matches!(a, Action::Send { .. })));
    assert!(matches!(refused(&c), Some(Refused::Deposed { .. })));
}

#[test]
fn a_write_without_a_fence_is_not_leading() {
    let mut c = call(marked(ReadBack::Consistent));
    c.step(at(0, None), Event::Start);
    c.step(at(0, None), Event::IntentAppended);
    assert_eq!(refused(&c), Some(&Refused::NotLeading));
}

#[test]
fn a_passed_fence_is_not_leading_not_merely_short() {
    let mut c = call(marked(ReadBack::Consistent));
    c.step(at(5, Some(5)), Event::Start);
    c.step(at(5, Some(5)), Event::IntentAppended);
    assert_eq!(refused(&c), Some(&Refused::NotLeading));
}

#[test]
fn a_fence_too_short_refuses_rather_than_sending_short() {
    let mut c = call(marked(ReadBack::Consistent));
    c.step(at(0, Some(2)), Event::Start);
    c.step(at(0, Some(2)), Event::IntentAppended);
    assert!(matches!(refused(&c), Some(Refused::FenceTooShort { .. })));
}

#[test]
fn a_write_never_outlives_its_fence() {
    let mut c = call(marked(ReadBack::Consistent));
    c.step(at(0, Some(6)), Event::Start);
    let actions = c.step(at(0, Some(6)), Event::IntentAppended);
    assert_eq!(actions, vec![Action::Send { bound: SEC * 5, idempotency_key: Some("call-1".into()) }]);
}

// Answers.

#[test]
fn a_write_answered_ok_is_done_and_recorded() {
    let mut c = sent_write(marked(ReadBack::Consistent));
    let actions = c.step(at(1, LEAD), Event::Answered(Answer::Ok));
    assert_eq!(actions, vec![Action::AppendOutcome { outcome: Settled::Done(Landed::Answered) }]);
}

#[test]
fn a_first_client_error_is_the_vendors_refusal() {
    let mut c = sent_write(marked(ReadBack::Consistent));
    c.step(at(1, LEAD), Event::Answered(Answer::ClientError { code: 422, conflict: true }));
    assert_eq!(refused(&c), Some(&Refused::Vendor { code: 422 }));
}

#[test]
fn a_server_error_on_a_write_is_unclear_and_reads_back() {
    let mut c = sent_write(marked(ReadBack::Consistent));
    let actions = c.step(at(1, LEAD), Event::Answered(Answer::ServerError { code: 502 }));
    assert_eq!(actions, vec![Action::SendReadBack { bound: SEC * 10 }]);
    assert!(matches!(c.state(), State::Reading { .. }));
}

#[test]
fn a_throttle_waits_without_spending_an_attempt() {
    let mut c = sent_write(marked(ReadBack::Consistent));
    c.step(at(1, LEAD), Event::Answered(Answer::Throttled { until: at_secs(40) }));
    assert_eq!(c.state(), &State::Waiting { until: at_secs(40), then: Next::Send });
    for round in 0..5 {
        let t = 40 + round * 40;
        c.step(at(t, LEAD), Event::Tick);
        c.step(at(t, LEAD), Event::Answered(Answer::Throttled { until: at_secs(t + 40) }));
    }
    assert!(refused(&c).is_none(), "throttles are not failures: {:?}", c.state());
}

// D's [a-call-has-a-total-bound].

#[test]
fn a_call_throttled_forever_ends_past_its_whole_bound() {
    let mut c = sent_write(marked(ReadBack::Consistent));
    let mut t = 1;
    while refused(&c).is_none() && t < 1000 {
        c.step(at(t, LEAD), Event::Answered(Answer::Throttled { until: at_secs(t + 50) }));
        t += 50;
        c.step(at(t, LEAD), Event::Tick);
    }
    assert!(matches!(refused(&c), Some(Refused::PastBound { .. })), "{:?}", c.state());
    assert!(t <= 350, "ended near total_until, at {t}");
}

#[test]
fn no_deadline_is_later_than_the_whole_bound() {
    let mut c = sent_write(marked(ReadBack::Consistent));
    c.step(at(1, LEAD), Event::Answered(Answer::Throttled { until: at_secs(9999) }));
    assert_eq!(c.deadline(), Some(at_secs(300)));
}

// D's [ours-is-decidable].

#[test]
fn ours_on_read_back_has_landed() {
    let mut c = sent_write(marked(ReadBack::Consistent));
    c.step(at(10, LEAD), Event::Tick);
    let actions = c.step(at(11, LEAD), Event::ReadBack(Found::Ours));
    assert_eq!(actions, vec![Action::AppendOutcome { outcome: Settled::Done(Landed::ReadBack) }]);
}

#[test]
fn theirs_on_read_back_is_lost_and_named() {
    let mut c = sent_write(marked(ReadBack::Consistent));
    c.step(at(10, LEAD), Event::Tick);
    c.step(at(11, LEAD), Event::ReadBack(Found::Theirs { named: "PR #12 by another".into() }));
    assert_eq!(refused(&c), Some(&Refused::Lost { named: "PR #12 by another".into() }));
}

#[test]
fn an_unrecognized_thing_is_never_taken_over() {
    let mut c = sent_write(marked(ReadBack::Consistent));
    c.step(at(10, LEAD), Event::Tick);
    c.step(at(11, LEAD), Event::ReadBack(Found::Unrecognized { named: "repo anemnez/x".into() }));
    assert_eq!(refused(&c), Some(&Refused::UnclearNamed { named: "repo anemnez/x".into() }));
}

#[test]
fn a_write_with_no_marker_is_unsettleable_never_resent() {
    let kind = Kind::Write(WriteKind { marker: Marker::None, read_back: ReadBack::Consistent });
    let mut c = sent_write(kind);
    let actions = c.step(at(10, LEAD), Event::Tick);
    assert!(!actions.iter().any(|a| matches!(a, Action::Send { .. } | Action::SendReadBack { .. })));
    assert_eq!(refused(&c), Some(&Refused::Unsettleable));
    assert!(actions.is_empty(), "it may have landed, so its intent stays unanswered: {actions:?}");
}

#[test]
fn a_write_with_no_read_back_is_unsettleable() {
    let kind = Kind::Write(WriteKind { marker: Marker::Declared("label".into()), read_back: ReadBack::None });
    let mut c = sent_write(kind);
    c.step(at(1, LEAD), Event::Lost { why: "connection reset".into() });
    assert_eq!(refused(&c), Some(&Refused::Unsettleable));
}

// D's [read-back-is-consistent].

#[test]
fn absent_on_a_consistent_read_resends_with_the_same_key() {
    let mut c = sent_write(marked(ReadBack::Consistent));
    c.step(at(10, LEAD), Event::Tick);
    c.step(at(11, LEAD), Event::ReadBack(Found::Absent));
    assert_eq!(c.state(), &State::Waiting { until: at_secs(12), then: Next::Send });
    let actions = c.step(at(12, LEAD), Event::Tick);
    assert_eq!(actions, vec![Action::Send { bound: SEC * 10, idempotency_key: Some("call-1".into()) }]);
}

#[test]
fn absent_on_a_lagging_read_waits_out_its_settle_window() {
    let mut c = sent_write(marked(ReadBack::Lagging { settle: SEC * 60 }));
    c.step(at(10, LEAD), Event::Tick);
    c.step(at(11, LEAD), Event::ReadBack(Found::Absent));
    assert_eq!(c.state(), &State::Waiting { until: at_secs(60), then: Next::ReadBack }, "read again, don't resend");
    c.step(at(60, LEAD), Event::Tick);
    assert!(matches!(c.state(), State::Reading { .. }));
    c.step(at(61, LEAD), Event::ReadBack(Found::Absent));
    let actions = c.step(at(62, LEAD), Event::Tick);
    assert!(actions.iter().any(|a| matches!(a, Action::Send { .. })), "past the window, Absent counts");
}

// D's [conflict-after-unclear-reads-back].

#[test]
fn a_conflict_after_unclear_reads_back_not_refused() {
    let mut c = sent_write(marked(ReadBack::Consistent));
    c.step(at(10, LEAD), Event::Tick);
    c.step(at(11, LEAD), Event::ReadBack(Found::Absent));
    c.step(at(12, LEAD), Event::Tick);
    let actions = c.step(at(13, LEAD), Event::Answered(Answer::ClientError { code: 409, conflict: true }));
    assert_eq!(actions, vec![Action::SendReadBack { bound: SEC * 10 }]);
    c.step(at(14, LEAD), Event::ReadBack(Found::Ours));
    assert_eq!(c.state(), &State::Settled(Settled::Done(Landed::ReadBack)));
}

// D's [new-holder-settles-first].

#[test]
fn a_new_holder_reads_back_before_it_resends_under_its_own_intent() {
    let mut c = Call::recover(request(marked(ReadBack::Consistent)), AGORA, at_secs(5), Stamped::Here(at_secs(0)))
        .expect("nested");
    let actions = c.step(at(5, LEAD), Event::Start);
    assert_eq!(actions, vec![Action::SendReadBack { bound: SEC * 10 }], "settle first");
    c.step(at(6, LEAD), Event::ReadBack(Found::Absent));
    let actions = c.step(at(7, LEAD), Event::Tick);
    assert_eq!(actions, vec![Action::AppendIntent { supersedes: true }], "its own intent before any resend");
}

/// D's [recovered-sent-at-is-not-another-hosts-host] (m/65112): Host is per machine, so an intent stamped on
/// another Mac starts the settle window at this holder's now.
#[test]
fn a_recovered_lagging_intent_from_another_host_waits_from_now() {
    let kind = marked(ReadBack::Lagging { settle: SEC * 60 });
    let mut c = Call::recover(request(kind), AGORA, at_secs(100), Stamped::Elsewhere).expect("nested");
    c.step(at(100, LEAD), Event::Start);
    c.step(at(101, LEAD), Event::ReadBack(Found::Absent));
    assert_eq!(c.state(), &State::Waiting { until: at_secs(160), then: Next::ReadBack }, "not before now + settle");
}

#[test]
fn a_read_back_never_outlives_its_fence() {
    let mut c = sent_write(marked(ReadBack::Consistent));
    c.step(at(10, Some(15)), Event::Tick);
    assert_eq!(c.state(), &State::Reading { deadline: at_secs(14), fence: Some(at_secs(15)) });
}

#[test]
fn a_write_that_may_have_landed_leaves_its_intent_unanswered() {
    let mut c = sent_write(marked(ReadBack::Consistent));
    let actions = c.step(at(300, LEAD), Event::Tick);
    assert!(matches!(refused(&c), Some(Refused::PastBound { .. })));
    assert!(actions.is_empty(), "no outcome: the next holder settles it by read-back");
}

#[test]
fn out_of_attempts_gives_up_naming_the_last_state() {
    let mut c = sent_write(marked(ReadBack::Consistent));
    for t in [1_u64, 20, 40] {
        c.step(at(t, LEAD), Event::NotSent { why: "connect refused".into() });
        c.step(at(t + 10, LEAD), Event::Tick);
    }
    assert!(matches!(refused(&c), Some(Refused::GaveUp { .. })), "{:?}", c.state());
}

#[test]
fn every_refusal_says_its_fix() {
    let all = [
        Refused::Deposed { why: String::new() },
        Refused::NotLeading,
        Refused::FenceTooShort { left: SEC },
        Refused::Vendor { code: 400 },
        Refused::Lost { named: String::new() },
        Refused::UnclearNamed { named: String::new() },
        Refused::Unsettleable,
        Refused::GaveUp { last: String::new() },
        Refused::PastBound { last: String::new() },
    ];
    for why in all {
        assert!(!why.fix().is_empty());
    }
}

// The walk: every order of events, up to a depth, keeps the invariants.

#[test]
fn every_order_of_events_keeps_the_invariants() {
    let kinds = [
        Kind::Read,
        marked(ReadBack::Consistent),
        marked(ReadBack::Lagging { settle: SEC * 30 }),
        Kind::Write(WriteKind { marker: Marker::None, read_back: ReadBack::Consistent }),
    ];
    let events = [
        Event::Start,
        Event::IntentAppended,
        Event::IntentRefused { why: "deposed".into() },
        Event::Answered(Answer::Ok),
        Event::Answered(Answer::Throttled { until: at_secs(400) }),
        Event::Answered(Answer::ClientError { code: 409, conflict: true }),
        Event::Answered(Answer::ServerError { code: 503 }),
        Event::NotSent { why: "refused".into() },
        Event::Lost { why: "reset".into() },
        Event::ReadBack(Found::Ours),
        Event::ReadBack(Found::Absent),
        Event::ReadBack(Found::Unclear),
        Event::Tick,
    ];
    let fences = [LEAD, Some(8), None];
    fn walk(c: &Call, t: u64, depth: u32, events: &[Event], fences: &[Option<u64>]) {
        if depth == 0 {
            return;
        }
        for event in events {
            for fence in fences {
                let mut next = c.clone();
                let jump = if matches!(event, Event::Tick) { 25 } else { 1 };
                next.step(at(t + jump, *fence), event.clone());
                assert_eq!(next.check(), Ok(()), "after {event:?} at {}", t + jump);
                walk(&next, t + jump, depth - 1, events, fences);
            }
        }
    }
    for kind in kinds {
        walk(&call(kind.clone()), 0, 3, &events, &fences);
        match Call::recover(request(kind), AGORA, at_secs(0), Stamped::Elsewhere) {
            Ok(recovered) => walk(&recovered, 0, 3, &events, &fences),
            Err(BuildError::NotAWrite) => {}
            Err(other) => panic!("{other:?}"),
        }
    }
}
