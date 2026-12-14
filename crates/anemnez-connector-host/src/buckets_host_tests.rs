//! The buckets' host, by value at handed-in instants: one account's call debits as it goes and another account isn't
//! held, a call told to wait takes nothing, many asking at once pass a bucket that admits one exactly once, a vendor's
//! wait holds the buckets it names (capped) and is said, and caught-up buckets are forgotten.

use std::time::Duration;

use anemnez_clock::{Backoff, ManualClock};
use anemnez_connector::buckets::{PACE_CHANGED, Pace};

use super::*;

const SECOND: Duration = Duration::from_secs(1);
const MAX_WAIT: Duration = Duration::from_secs(60);

fn t0() -> Host {
    ManualClock::new().clock().now_host()
}

fn pacing() -> Pacing {
    let backoff = Backoff { initial: SECOND, factor: 2, max: MAX_WAIT, jitter_permille: 0 };
    Pacing::new(RatePolicy { max_wait: MAX_WAIT, backoff })
}

fn chat(key: &str) -> Under {
    Under::paced(key, Pace::every(SECOND))
}

/// An account's second call to one bucket waits its pace, and nothing else is held by it: another bucket, another
/// account. Red with the debit left out, or the buckets keyed by bucket alone.
#[test]
fn a_call_debits_its_buckets_and_holds_no_other_account() {
    let t0 = t0();
    let pacing = pacing();
    assert_eq!(pacing.ask("one", &[chat("a")], t0), Ok(None), "the first goes");
    assert_eq!(pacing.ask("one", &[chat("a")], t0), Ok(Some(t0.plus(SECOND))), "the second waits its pace");
    assert_eq!(pacing.ask("one", &[chat("b")], t0), Ok(None), "another bucket isn't held by it");
    assert_eq!(pacing.ask("two", &[chat("a")], t0), Ok(None), "another account isn't held by it");
    assert_eq!(pacing.ask("one", &[chat("a")], t0.plus(SECOND)), Ok(None), "due, it goes");
}

/// A call held by one of its buckets has taken nothing from the others. Red with a debit on Wait.
#[test]
fn a_call_told_to_wait_takes_nothing() {
    let t0 = t0();
    let pacing = pacing();
    assert_eq!(pacing.ask("one", &[chat("a")], t0), Ok(None));
    assert_eq!(pacing.ask("one", &[chat("a"), chat("b")], t0), Ok(Some(t0.plus(SECOND))), "a holds it");
    assert_eq!(pacing.ask("one", &[chat("b")], t0), Ok(None), "b gave nothing to the call a held");
}

/// Ask and debit are one hold: of many calls asking one bucket in one instant, from many threads, exactly one goes.
/// Red with the ask and the debit taken in two holds.
#[test]
fn many_asking_at_once_pass_a_bucket_that_admits_one_once() {
    let t0 = t0();
    let pacing = pacing();
    let went: usize = std::thread::scope(|scope| {
        let asks: Vec<_> = (0..16).map(|_| scope.spawn(|| pacing.ask("one", &[chat("a")], t0))).collect();
        asks.into_iter().map(|ask| usize::from(ask.join().expect("an ask") == Ok(None))).sum()
    });
    assert_eq!(went, 1, "one goes, the rest wait");
}

/// A vendor's named wait holds the buckets the call fell under until it ends, capped at the policy's max_wait, and
/// another account isn't held. Red with the answer unlearned, or the cap left out.
#[test]
fn a_vendors_wait_holds_its_buckets_capped() {
    let t0 = t0();
    let pacing = pacing();
    let flood = Signal { retry_after: Some(Duration::from_secs(7)), secondary: true, ..Signal::default() };
    pacing.answered("one", &[chat("a")], t0, &flood, 0);
    let until = t0.plus(Duration::from_secs(7));
    assert_eq!(pacing.ask("one", &[chat("a")], t0.plus(SECOND)), Ok(Some(until)));
    assert_eq!(pacing.ask("two", &[chat("a")], t0.plus(SECOND)), Ok(None), "another account isn't held");
    assert_eq!(pacing.ask("one", &[chat("a")], until), Ok(None), "its wait over, it goes");
    let day = Signal { retry_after: Some(Duration::from_secs(86_400)), ..Signal::default() };
    pacing.answered("three", &[chat("a")], t0, &day, 0);
    assert_eq!(pacing.ask("three", &[chat("a")], t0), Ok(Some(t0.plus(MAX_WAIT))), "a day asked is capped");
}

/// Every hold is said by event, a bucket's and the vendor's, and an answer that asks no wait isn't one. Red with
/// either hold uncounted.
#[test]
fn each_hold_is_said_as_it_happens() {
    let t0 = t0();
    let pacing = pacing();
    let mut holds = pacing.holds();
    assert_eq!(*holds.borrow_and_update(), 0);
    assert_eq!(pacing.ask("one", &[chat("a")], t0), Ok(None));
    assert!(!holds.has_changed().expect("held open"), "a call that goes is no hold");
    assert!(pacing.ask("one", &[chat("a")], t0).expect("asked").is_some());
    assert_eq!(*holds.borrow_and_update(), 1, "the bucket's hold");
    pacing.answered("one", &[chat("a")], t0, &Signal { remaining: Some(9), ..Signal::default() }, 0);
    assert!(!holds.has_changed().expect("held open"), "an answer that asks no wait is no hold");
    pacing.answered("one", &[chat("a")], t0, &Signal { retry_after: Some(SECOND), ..Signal::default() }, 0);
    assert_eq!(*holds.borrow_and_update(), 2, "the vendor's hold");
}

/// The kernel's refusal is said whole and the call doesn't go: one key asked under two paces. Red with it swallowed.
#[test]
fn a_key_asked_under_another_pace_is_refused() {
    let t0 = t0();
    let pacing = pacing();
    assert_eq!(pacing.ask("one", &[chat("a")], t0), Ok(None));
    let other = Under::paced("a", Pace::every(SECOND * 3));
    let refused = pacing.ask("one", &[other], t0).expect_err("refused");
    assert!(refused.starts_with(PACE_CHANGED), "{refused}");
}

/// Caught-up buckets are forgotten, so an account's buckets don't grow per key ever asked. Red with `kept` unticked.
#[test]
fn caught_up_buckets_are_forgotten() {
    let t0 = t0();
    let pacing = pacing();
    for key in ["a", "b", "c"] {
        assert_eq!(pacing.ask("one", &[chat(key)], t0), Ok(None));
    }
    assert_eq!(pacing.kept("one", t0), 3);
    assert_eq!(pacing.kept("one", t0.plus(SECOND)), 0);
    assert_eq!(pacing.kept("nobody", t0), 0);
}

/// Many accounts asked once, then nothing kept once their waits pass: an account whose buckets have all caught up is
/// forgotten whole on the next ask, never kept as an empty entry (M's should an-account-is-forgotten-too, m/94166). Red
/// with only the asked account's buckets ticked.
#[test]
fn an_account_whose_buckets_caught_up_is_forgotten_whole() {
    let t0 = t0();
    let pacing = pacing();
    for n in 0..1000 {
        assert_eq!(pacing.ask(&format!("installation-{n}"), &[chat("a")], t0), Ok(None));
    }
    assert_eq!(pacing.accounts(), 1000, "each has a wait standing");
    assert_eq!(pacing.ask("another", &[chat("a")], t0.plus(SECOND)), Ok(None));
    assert_eq!(pacing.accounts(), 1, "only the account just asked keeps a bucket");
    assert_eq!(pacing.kept("installation-0", t0.plus(SECOND)), 0, "and the forgotten keep none");
}
