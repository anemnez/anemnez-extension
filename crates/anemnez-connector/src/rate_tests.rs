//! One row per transition of CONNECTOR.md §2, each by value, then a walk of answer orders checking the
//! invariants after every step.

use super::*;

const SEC: Duration = Duration::from_secs(1);

fn policy() -> RatePolicy {
    RatePolicy { max_wait: SEC * 900, backoff: Backoff { initial: SEC, factor: 2, max: SEC * 60, jitter_permille: 0 } }
}

fn at(secs: u64) -> Host {
    Host::from_wire_nanos(1_000_000_000_000 + secs * 1_000_000_000)
}

#[test]
fn a_new_holder_starts_open_knowing_nothing() {
    let rate = Rate::new(policy());
    assert_eq!(rate.state(), RateState::Open);
    assert_eq!(rate.live_limit(), None);
    assert_eq!(rate.remaining(), None);
    assert_eq!(rate.may_send(at(0)), Gate::Go);
    assert_eq!(rate.deadline(), None);
}

#[test]
fn the_first_answer_teaches_the_live_limit() {
    let mut rate = Rate::new(policy());
    rate.answered(at(0), &Signal { limit: Some(5000), remaining: Some(4200), ..Signal::default() }, 0);
    assert_eq!(rate.live_limit(), Some(5000));
    assert_eq!(rate.remaining(), Some(4200));
    assert_eq!(rate.state(), RateState::Open);
}

#[test]
fn a_spent_budget_throttles_until_its_reset() {
    let mut rate = Rate::new(policy());
    rate.answered(at(0), &Signal { remaining: Some(0), reset_in: Some(SEC * 120), ..Signal::default() }, 0);
    assert_eq!(rate.state(), RateState::Throttled { until: at(120), capped: false });
    assert_eq!(rate.may_send(at(60)), Gate::Wait { until: at(120), banned: false });
    assert_eq!(rate.deadline(), Some(at(120)));
}

#[test]
fn a_secondary_limit_bans_for_its_retry_after() {
    let mut rate = Rate::new(policy());
    rate.answered(at(0), &Signal { secondary: true, retry_after: Some(SEC * 30), ..Signal::default() }, 0);
    assert_eq!(rate.state(), RateState::Banned { until: at(30), capped: false });
    assert_eq!(rate.may_send(at(10)), Gate::Wait { until: at(30), banned: true });
}

#[test]
fn a_secondary_limit_naming_no_wait_grows_on_backoff() {
    let mut rate = Rate::new(policy());
    let bare = Signal { secondary: true, ..Signal::default() };
    rate.answered(at(0), &bare, 0);
    assert_eq!(rate.state(), RateState::Banned { until: at(1), capped: false });
    rate.tick(at(1));
    rate.answered(at(1), &bare, 0);
    assert_eq!(rate.state(), RateState::Banned { until: at(3), capped: false }, "the second in a row waits 2 s");
}

#[test]
fn an_ordinary_answer_resets_the_streak() {
    let mut rate = Rate::new(policy());
    let bare = Signal { secondary: true, ..Signal::default() };
    rate.answered(at(0), &bare, 0);
    rate.tick(at(1));
    rate.answered(at(1), &Signal { remaining: Some(10), ..Signal::default() }, 0);
    rate.answered(at(2), &bare, 0);
    assert_eq!(rate.state(), RateState::Banned { until: at(3), capped: false }, "back to the first delay");
}

#[test]
fn a_wait_past_max_wait_is_capped_and_said() {
    let mut rate = Rate::new(policy());
    rate.answered(at(0), &Signal { remaining: Some(0), reset_in: Some(SEC * 86_400), ..Signal::default() }, 0);
    assert_eq!(rate.state(), RateState::Throttled { until: at(900), capped: true });
}

#[test]
fn a_late_answer_never_shortens_a_wait() {
    let mut rate = Rate::new(policy());
    rate.answered(at(0), &Signal { secondary: true, retry_after: Some(SEC * 60), ..Signal::default() }, 0);
    rate.answered(at(1), &Signal { remaining: Some(0), reset_in: Some(SEC * 5), ..Signal::default() }, 0);
    assert_eq!(rate.state(), RateState::Banned { until: at(60), capped: false });
}

#[test]
fn a_tick_at_until_opens() {
    let mut rate = Rate::new(policy());
    rate.answered(at(0), &Signal { remaining: Some(0), reset_in: Some(SEC * 10), ..Signal::default() }, 0);
    rate.tick(at(9));
    assert!(matches!(rate.state(), RateState::Throttled { .. }));
    rate.tick(at(10));
    assert_eq!(rate.state(), RateState::Open);
    assert_eq!(rate.deadline(), None);
}

#[test]
fn every_order_of_answers_keeps_the_invariants() {
    let signals = [
        Signal { remaining: Some(5), limit: Some(5000), ..Signal::default() },
        Signal { remaining: Some(0), reset_in: Some(SEC * 50), ..Signal::default() },
        Signal { remaining: Some(0), reset_in: Some(SEC * 100_000), ..Signal::default() },
        Signal { secondary: true, ..Signal::default() },
        Signal { secondary: true, retry_after: Some(SEC * 2000), ..Signal::default() },
        Signal { retry_after: Some(SEC * 7), ..Signal::default() },
    ];
    fn walk(rate: &Rate, now: u64, depth: u32, signals: &[Signal]) {
        if depth == 0 {
            return;
        }
        for (i, signal) in signals.iter().enumerate() {
            let mut next = rate.clone();
            next.answered(at(now), signal, u32::try_from(i).unwrap_or(0) * 1_000_000);
            assert_eq!(next.check(), Ok(()));
            walk(&next, now + 3, depth - 1, signals);
        }
        let mut ticked = rate.clone();
        let later = rate.deadline().map_or(now + 1, |d| d.saturating_since(at(0)).as_secs());
        ticked.tick(at(later.max(now)));
        assert_eq!(ticked.check(), Ok(()));
        assert!(matches!(ticked.state(), RateState::Open), "a tick at the deadline opens");
        walk(&ticked, later.max(now) + 1, depth - 1, signals);
    }
    walk(&Rate::new(policy()), 0, 5, &signals);
}
