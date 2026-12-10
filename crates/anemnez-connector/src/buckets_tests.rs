//! One row per rule of CONNECTOR.md §2's buckets per call, each by value, then a walk of calls and answers checking
//! the invariants after every step.

use anemnez_clock::Backoff;

use super::*;

const SEC: Duration = Duration::from_secs(1);

fn policy() -> RatePolicy {
    RatePolicy { max_wait: SEC * 900, backoff: Backoff { initial: SEC, factor: 2, max: SEC * 60, jitter_permille: 0 } }
}

fn at_ms(ms: u64) -> Host {
    Host::from_wire_nanos(1_000_000_000_000 + ms * 1_000_000)
}

/// Slack's post: the account's tier bucket (vendor-said only) and its channel's, one a second.
fn post(channel: &str) -> Vec<Under> {
    vec![Under::said("tier:special"), Under::paced(format!("channel:{channel}"), Pace::every(SEC))]
}

fn wait_until(gate: Gate) -> Option<Host> {
    match gate {
        Gate::Go => None,
        Gate::Wait { until, .. } => Some(until),
    }
}

#[test]
fn a_new_holder_lets_any_call_go() {
    let buckets = Buckets::new(policy());
    assert_eq!(buckets.may_send(at_ms(0), &post("c1")).expect("one pace"), Gate::Go);
    assert_eq!(buckets.deadline(), None);
    assert!(buckets.is_empty(), "asking made nothing");
}

/// A pace of one a second: the second call to a channel waits a second after the first went, and another channel's
/// bucket is its own.
#[test]
fn a_paced_bucket_lets_one_go_each_per() {
    let mut buckets = Buckets::new(policy());
    buckets.went(at_ms(0), &post("c1"));
    assert_eq!(wait_until(buckets.may_send(at_ms(400), &post("c1")).expect("one pace")), Some(at_ms(1000)));
    assert_eq!(buckets.may_send(at_ms(400), &post("c2")).expect("one pace"), Gate::Go, "another channel's own bucket");
    assert_eq!(buckets.may_send(at_ms(1000), &post("c1")).expect("one pace"), Gate::Go);
    assert_eq!(buckets.deadline(), Some(at_ms(1000)));
}

/// A burst lets that many go at once after a quiet spell, then one each per.
#[test]
fn a_burst_goes_at_once_then_paced() {
    let global = [Under::paced("global", Pace { per: SEC / 30, burst: 30 })];
    let mut buckets = Buckets::new(policy());
    for n in 0..30 {
        assert_eq!(buckets.may_send(at_ms(0), &global).expect("one pace"), Gate::Go, "call {n} of the burst");
        buckets.went(at_ms(0), &global);
    }
    let until = wait_until(buckets.may_send(at_ms(0), &global).expect("one pace")).expect("the 31st waits");
    assert!(until > at_ms(0) && until <= at_ms(34), "{until:?}: one per thirtieth of a second");
    buckets.check(at_ms(0)).expect("the invariants hold");
}

/// Asking is a read: a call that waits on a spent bucket takes nothing from the quiet ones it also falls under.
#[test]
fn asking_debits_nothing() {
    let mut buckets = Buckets::new(policy());
    buckets.went(at_ms(0), &post("c1"));
    let both = [Under::paced("channel:c1", Pace::every(SEC)), Under::paced("channel:c2", Pace::every(SEC))];
    assert!(matches!(buckets.may_send(at_ms(10), &both).expect("one pace"), Gate::Wait { .. }), "c1 is spent");
    assert_eq!(buckets.may_send(at_ms(10), &post("c2")).expect("one pace"), Gate::Go, "c2 was asked, never debited");
}

/// A call goes at the latest of its buckets' waits: the vendor's and the pace's, whichever is later.
#[test]
fn a_call_waits_for_the_latest_of_its_buckets() {
    let mut buckets = Buckets::new(policy());
    buckets.went(at_ms(0), &post("c1"));
    let limited = Signal { retry_after: Some(SEC * 5), ..Signal::default() };
    buckets.answered(at_ms(0), &post("c1"), &limited, 0);
    assert_eq!(
        wait_until(buckets.may_send(at_ms(500), &post("c1")).expect("one pace")),
        Some(at_ms(5000)),
        "the vendor's is later"
    );
    assert_eq!(
        wait_until(buckets.may_send(at_ms(500), &post("c2")).expect("one pace")),
        Some(at_ms(5000)),
        "the tier holds c2 too"
    );
}

/// A secondary limit on the global bucket holds every call that falls under it, banned.
#[test]
fn a_ban_on_a_shared_bucket_holds_every_call_under_it() {
    let mut buckets = Buckets::new(policy());
    let banned = Signal { secondary: true, retry_after: Some(SEC * 3), ..Signal::default() };
    buckets.answered(at_ms(0), &[Under::said("global")], &banned, 0);
    let call = [Under::said("global"), Under::paced("chat:9", Pace::every(SEC))];
    assert_eq!(buckets.may_send(at_ms(1), &call).expect("one pace"), Gate::Wait { until: at_ms(3000), banned: true });
}

/// A bucket caught up and open holds nothing a fresh one wouldn't, so a tick forgets it: one per channel never grows
/// without bound.
#[test]
fn a_caught_up_bucket_is_forgotten() {
    let mut buckets = Buckets::new(policy());
    for c in 0..100 {
        buckets.went(at_ms(0), &post(&format!("c{c}")));
    }
    assert_eq!(buckets.len(), 101, "a channel each, and the tier");
    buckets.tick(at_ms(1000));
    assert!(buckets.is_empty(), "every pace caught up and nothing said: {}", buckets.len());
    assert_eq!(buckets.may_send(at_ms(1000), &post("c1")).expect("one pace"), Gate::Go);
}

/// A walk of calls and answers over a few buckets: a call goes only when may_send says Go, and every invariant holds
/// after every step.
#[test]
fn every_walk_keeps_the_invariants() {
    for seed in 0..64u64 {
        let mut buckets = Buckets::new(policy());
        let mut now = 0u64;
        let mut draw = seed;
        for _ in 0..200 {
            draw = draw.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let call = post(&format!("c{}", (draw >> 33) % 3));
            match (draw >> 40) % 4 {
                0 | 1 => {
                    if buckets.may_send(at_ms(now), &call).expect("one pace") == Gate::Go {
                        buckets.went(at_ms(now), &call);
                    }
                }
                2 => {
                    let signal =
                        Signal { retry_after: Some(Duration::from_millis((draw >> 20) % 3000)), ..Signal::default() };
                    buckets.answered(at_ms(now), &call, &signal, 0);
                }
                _ => {
                    now += (draw >> 12) % 700;
                    buckets.tick(at_ms(now));
                }
            }
            buckets.check(at_ms(now)).unwrap_or_else(|why| panic!("seed {seed} at {now} ms: {why}"));
        }
    }
}

/// An answer's budget is the account's: it teaches only the buckets the vendor counts (`told`), never a channel's beside
/// them, so a channel's bucket is still forgotten once caught up (E m/82468). A wait in the same answer holds them all.
/// Red with every bucket taking the budget: the channels' buckets keep the account's count and are never forgotten.
#[test]
fn an_answers_budget_is_only_the_told_buckets() {
    let mut buckets = Buckets::new(policy());
    let counted = Signal { limit: Some(5000), remaining: Some(4200), ..Signal::default() };
    for channel in ["c1", "c2"] {
        buckets.went(at_ms(0), &post(channel));
        buckets.answered(at_ms(0), &post(channel), &counted, 0);
    }
    buckets.tick(at_ms(1000));
    assert_eq!(buckets.len(), 1, "only the tier holds the account's count: {buckets:?}");
    let waited = Signal { retry_after: Some(SEC * 2), remaining: Some(0), ..Signal::default() };
    buckets.answered(at_ms(1000), &post("c1"), &waited, 0);
    assert_eq!(
        wait_until(buckets.may_send(at_ms(1000), &post("c3")).expect("one pace")),
        Some(at_ms(3000)),
        "the tier waits"
    );
}

/// One key, one pace, refused before the call goes (J m/82700): asking a pacing bucket under another pace is
/// `pace-changed`, and a call that went is always debited, under the bucket's own pace, so the buckets never undercount
/// a call the vendor saw.
#[test]
fn a_bucket_asked_under_another_pace_is_refused_before_the_call() {
    let mut buckets = Buckets::new(policy());
    buckets.went(at_ms(0), &post("c1"));
    let other = [Under::paced("channel:c1", Pace::every(SEC * 2))];
    let refused = buckets.may_send(at_ms(10), &other).expect_err("another pace");
    assert!(refused.starts_with(PACE_CHANGED), "{refused}");
    assert_eq!(buckets.may_send(at_ms(1000), &post("c1")).expect("its own pace"), Gate::Go);
    buckets.went(at_ms(1000), &other);
    assert_eq!(
        buckets.may_send(at_ms(1000), &post("c1")).expect("its own pace"),
        Gate::Wait { until: at_ms(2000), banned: false },
        "a call that went is debited, under the bucket's own pace of one a second, never the other's two"
    );
}
