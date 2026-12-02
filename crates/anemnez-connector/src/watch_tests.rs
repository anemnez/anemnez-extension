//! One row per transition of CONNECTOR.md §4 and D's must (m/65191), each by value; then a walk of event orders
//! checking the invariants and that no record is ever appended after the chain holds it.

use super::*;

const SEC: Duration = Duration::from_secs(1);

fn h(secs: u64) -> Host {
    Host::from_wire_nanos(1_000_000_000_000 + secs * 1_000_000_000)
}

fn go(secs: u64) -> At {
    At { now: h(secs), gate: Gate::Go, jitter: 0 }
}

fn policy() -> WatchPolicy {
    WatchPolicy {
        period: SEC * 60,
        bound: SEC * 10,
        backoff: Backoff { initial: SEC * 5, factor: 2, max: SEC * 600, jitter_permille: 0 },
        said_after: 3,
    }
}

const ASK: Action = Action::Ask { bound: Duration::from_secs(10) };

fn append(record: u64) -> Action {
    Action::AppendFacts { record, bound: SEC * 10 }
}

fn asking() -> Watch {
    let mut w = Watch::resume(policy(), 0, h(0));
    assert_eq!(w.step(go(0), Event::Tick), vec![ASK]);
    w
}

#[test]
fn a_new_holder_asks_at_once_from_the_chains_last_record() {
    let mut w = Watch::resume(policy(), 41, h(100));
    assert_eq!(w.deadline(), Some(h(100)));
    w.step(go(100), Event::Tick);
    assert_eq!(w.step(go(101), Event::Answered { changed: true, poll_interval: None }), vec![append(42)]);
}

#[test]
fn the_rate_gate_moves_the_ask() {
    let mut w = Watch::resume(policy(), 0, h(0));
    let held = At { now: h(0), gate: Gate::Wait { until: h(30), banned: false }, jitter: 0 };
    assert_eq!(w.step(held, Event::Tick), vec![]);
    assert_eq!(w.state(), &State::Idle { next: h(30) });
}

#[test]
fn a_304_goes_back_to_idle_for_a_period() {
    let mut w = asking();
    assert_eq!(w.step(go(1), Event::Answered { changed: false, poll_interval: None }), vec![]);
    assert_eq!(w.state(), &State::Idle { next: h(61) });
}

#[test]
fn the_vendors_poll_interval_lengthens_never_shortens() {
    let mut w = asking();
    w.step(go(1), Event::Answered { changed: false, poll_interval: Some(SEC * 90) });
    assert_eq!(w.state(), &State::Idle { next: h(91) });
    w.step(go(91), Event::Tick);
    w.step(go(92), Event::Answered { changed: false, poll_interval: Some(SEC * 10) });
    assert_eq!(w.state(), &State::Idle { next: h(152) });
}

#[test]
fn a_change_is_recorded_before_the_next_ask() {
    let mut w = asking();
    assert_eq!(w.step(go(1), Event::Answered { changed: true, poll_interval: None }), vec![append(1)]);
    assert_eq!(w.step(go(2), Event::Recorded), vec![]);
    assert_eq!(w.recorded(), 1);
    assert_eq!(w.state(), &State::Idle { next: h(62) });
}

/// D's [append-unclear-reads-the-chain]: an append that times out and turns out to have landed is said once.
#[test]
fn an_append_that_times_out_and_landed_is_said_once() {
    let mut w = asking();
    w.step(go(1), Event::Answered { changed: true, poll_interval: None });
    assert_eq!(w.step(go(11), Event::Tick), vec![Action::ReadChainTail { record: 1, read: 1, bound: SEC * 10 }]);
    assert_eq!(w.step(go(12), Event::ChainRead { read: 1, found: Chain::Ours }), vec![], "never appended again");
    assert_eq!(w.recorded(), 1);
    w.step(go(72), Event::Tick);
    assert_eq!(w.step(go(73), Event::Answered { changed: true, poll_interval: None }), vec![append(2)]);
}

#[test]
fn an_unanswered_append_found_absent_appends_the_same_record_never_asks_again() {
    let mut w = asking();
    w.step(go(1), Event::Answered { changed: true, poll_interval: None });
    w.step(go(2), Event::AppendUnclear);
    assert_eq!(
        w.step(go(3), Event::ChainRead { read: 1, found: Chain::Absent }),
        vec![append(1)],
        "the same id, no Ask"
    );
}

#[test]
fn another_holders_record_stops_the_watch_by_name() {
    let mut w = asking();
    w.step(go(1), Event::Answered { changed: true, poll_interval: None });
    w.step(go(2), Event::AppendUnclear);
    let actions =
        w.step(go(3), Event::ChainRead { read: 1, found: Chain::Theirs { named: "term 9 on studio".into() } });
    assert!(matches!(&actions[..], [Action::Say(Said::Stopped { .. })]), "{actions:?}");
    assert!(matches!(w.state(), State::Stopped { .. }));
}

#[test]
fn an_unclear_chain_read_reads_again_on_backoff() {
    let mut w = asking();
    w.step(go(1), Event::Answered { changed: true, poll_interval: None });
    w.step(go(2), Event::AppendUnclear);
    assert_eq!(w.step(go(3), Event::ChainRead { read: 1, found: Chain::Unclear }), vec![]);
    assert_eq!(w.state(), &State::Settling { record: 1, deadline: h(8), reading: false });
    assert_eq!(w.step(go(8), Event::Tick), vec![Action::ReadChainTail { record: 1, read: 2, bound: SEC * 10 }]);
}

/// D's [read-keyed] (m/65339): an answer to an earlier chain read, arriving during a later one, is dropped.
#[test]
fn a_stale_chain_read_never_appends_again() {
    let mut w = asking();
    w.step(go(1), Event::Answered { changed: true, poll_interval: None });
    w.step(go(2), Event::AppendUnclear);
    w.step(go(3), Event::ChainRead { read: 1, found: Chain::Absent });
    let reread = w.step(go(4), Event::AppendUnclear);
    assert_eq!(reread, vec![Action::ReadChainTail { record: 1, read: 2, bound: SEC * 10 }]);
    assert_eq!(w.step(go(5), Event::ChainRead { read: 1, found: Chain::Absent }), vec![], "read 1's answer, late");
    assert_eq!(w.step(go(6), Event::ChainRead { read: 2, found: Chain::Ours }), vec![]);
    assert_eq!(w.recorded(), 1);
}

/// M's [refused-append-is-read] (m/65402, rule 5): a re-append refused by our own late-landing record is read by
/// value, and lands; it never stops as deposed.
#[test]
fn a_reappend_refused_by_our_own_late_record_lands() {
    let mut w = asking();
    w.step(go(1), Event::Answered { changed: true, poll_interval: None });
    w.step(go(2), Event::AppendUnclear);
    w.step(go(3), Event::ChainRead { read: 1, found: Chain::Absent });
    let read = w.step(go(4), Event::RecordRefused { why: "position 1 taken".into() });
    assert_eq!(read, vec![Action::ReadChainTail { record: 1, read: 2, bound: SEC * 10 }]);
    w.step(go(5), Event::ChainRead { read: 2, found: Chain::Ours });
    assert_eq!(w.recorded(), 1);
    assert!(matches!(w.state(), State::Idle { .. }), "never Stopped: {:?}", w.state());
}

/// D's [refused-then-absent-waits] (m/65454): a chain that refuses every append while every read says Absent is
/// re-appended on Backoff, never back to back, and said once.
#[test]
fn a_chain_refusing_every_append_is_backed_off_and_said_once() {
    let mut w = asking();
    w.step(go(1), Event::Answered { changed: true, poll_interval: None });
    let mut t = 2;
    let mut appends = Vec::new();
    let mut said = 0;
    for round in 0..6_u64 {
        w.step(go(t), Event::RecordRefused { why: "fence".into() });
        let actions = w.step(go(t), Event::ChainRead { read: round + 1, found: Chain::Absent });
        assert!(
            !actions.iter().any(|a| matches!(a, Action::AppendFacts { .. })),
            "never re-appended at once after a refusal: {actions:?}"
        );
        said += actions.iter().filter(|a| matches!(a, Action::Say(Said::Failing { .. }))).count();
        let next = w.deadline().expect("a wait");
        assert!(next > h(t), "spaced by Backoff");
        t = next.saturating_since(h(0)).as_secs();
        appends.extend(w.step(go(t), Event::Tick));
    }
    assert_eq!(appends.len(), 6, "one append per round: {appends:?}");
    assert_eq!(said, 1, "said once");
    let back = w.step(go(t + 1), Event::Recorded);
    assert_eq!(back, vec![Action::Say(Said::Answering)], "and once more when it lands");
}

#[test]
fn a_refused_append_is_deposed() {
    let mut w = asking();
    w.step(go(1), Event::Answered { changed: true, poll_interval: None });
    w.step(go(2), Event::RecordRefused { why: "term 8 is behind 9".into() });
    w.step(go(3), Event::ChainRead { read: 1, found: Chain::Theirs { named: "term 9".into() } });
    assert!(matches!(w.state(), State::Stopped { .. }), "deposed only on another's record, read by value");
}

#[test]
fn an_outage_is_never_stopped_and_is_said_once_after_said_after() {
    let mut w = asking();
    let mut said = Vec::new();
    let mut t = 1;
    for _ in 0..6 {
        said.extend(w.step(go(t), Event::Failed { why: "503".into() }));
        assert!(matches!(w.state(), State::Idle { .. }), "never Stopped");
        t = w.deadline().map_or(t, |d| d.saturating_since(h(0)).as_secs());
        w.step(go(t), Event::Tick);
    }
    assert_eq!(said.len(), 1, "said once: {said:?}");
    assert!(matches!(&said[0], Action::Say(Said::Failing { since, .. }) if *since == h(1)));
    let back = w.step(go(t + 1), Event::Answered { changed: false, poll_interval: None });
    assert_eq!(back, vec![Action::Say(Said::Answering)], "and once more on recovery");
}

#[test]
fn a_gone_repo_stops_the_watch_by_name() {
    let mut w = asking();
    w.step(go(1), Event::Gone { why: "404: repo moved".into() });
    assert_eq!(w.state(), &State::Stopped { why: "404: repo moved".into() });
}

#[test]
fn every_order_of_events_keeps_the_invariants_and_never_appends_a_recorded_record() {
    let events = [
        Event::Tick,
        Event::Answered { changed: true, poll_interval: None },
        Event::Answered { changed: false, poll_interval: Some(SEC * 120) },
        Event::Failed { why: "503".into() },
        Event::Recorded,
        Event::AppendUnclear,
        Event::RecordRefused { why: "fence".into() },
        Event::ChainRead { read: 1, found: Chain::Ours },
        Event::ChainRead { read: 1, found: Chain::Absent },
        Event::ChainRead { read: 2, found: Chain::Absent },
        Event::ChainRead { read: 2, found: Chain::Unclear },
    ];
    fn walk(w: &Watch, now: u64, depth: u32, events: &[Event]) {
        if depth == 0 {
            return;
        }
        for event in events {
            for jump in [1, 15, 700] {
                let mut next = w.clone();
                let actions = next.step(go(now + jump), event.clone());
                assert_eq!(next.check(), Ok(()));
                for action in &actions {
                    if let Action::AppendFacts { record, .. } = action {
                        assert!(*record > w.recorded(), "record {record} appended after the chain held it");
                    }
                }
                assert!(next.recorded() >= w.recorded(), "the chain's record never goes back");
                walk(&next, now + jump, depth - 1, events);
            }
        }
    }
    walk(&Watch::resume(policy(), 0, h(0)), 0, 5, &events);
}
