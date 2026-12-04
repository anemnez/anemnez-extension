//! One row per transition of CONNECTOR.md §3, each by value; then a walk of event orders checking the invariants and
//! that no step ever starts a mint while one is in flight.

use super::*;

const SEC: Duration = Duration::from_secs(1);

fn at(secs: u64) -> Host {
    Host::from_wire_nanos(1_000_000_000_000 + secs * 1_000_000_000)
}

fn policy() -> TokenPolicy {
    TokenPolicy {
        lead: SEC * 120,
        min_life: SEC * 30,
        mint_bound: SEC * 10,
        backoff: Backoff { initial: SEC * 2, factor: 2, max: SEC * 60, jitter_permille: 0 },
        jwt_ttl: Some(SEC * 600),
    }
}

fn token() -> Token {
    Token::new(policy()).expect("a policy under the floor")
}

/// The mint the machine starts as its `attempt`th.
fn mint(attempt: u64) -> Action {
    Action::Mint { bound: Duration::from_secs(10), attempt }
}

fn fresh_until(expires: u64) -> Token {
    let mut t = token();
    assert_eq!(t.step(at(0), 0, Event::Need), vec![mint(t.attempt())]);
    t.step(at(1), 0, Event::Minted { attempt: t.attempt(), expires: Some(at(expires)) });
    assert_eq!(t.state(), &State::Fresh { expires: Some(at(expires)) });
    t
}

#[test]
fn a_policy_at_the_reanswer_floor_is_refused() {
    // ttl 600 s: the floor is 240 s.
    let mut p = policy();
    p.lead = SEC * 210;
    p.min_life = SEC * 30;
    assert!(matches!(Token::new(p), Err(PolicyError::LeadPastReanswerFloor { .. })));
    p.lead = SEC * 209;
    assert!(Token::new(p).is_ok());
    p.jwt_ttl = None;
    p.lead = SEC * 9999;
    assert!(Token::new(p).is_ok(), "no re-answer, no floor");
}

#[test]
fn a_need_mints_once_and_a_second_need_waits_for_it() {
    let mut t = token();
    assert_eq!(t.step(at(0), 0, Event::Need), vec![mint(t.attempt())]);
    assert_eq!(t.step(at(0), 0, Event::Need), vec![], "one mint in flight");
    assert_eq!(t.usable(at(0)), None);
}

#[test]
fn a_fresh_token_is_usable_until_min_life_remains() {
    let t = fresh_until(3600);
    assert_eq!(t.usable(at(3570)), Some(Some(at(3600))));
    assert_eq!(t.usable(at(3571)), None, "under min_life it never leaves on a call");
}

#[test]
fn a_token_that_doesnt_expire_is_fresh_until_rejected() {
    let mut t = token();
    t.step(at(0), 0, Event::Need);
    t.step(at(1), 0, Event::Minted { attempt: t.attempt(), expires: None });
    assert_eq!(t.usable(at(1_000_000)), Some(None));
    assert_eq!(t.deadline(), None);
}

#[test]
fn refresh_starts_lead_before_expiry_and_the_old_token_stays_usable() {
    let mut t = fresh_until(3600);
    assert_eq!(t.deadline(), Some(at(3480)));
    assert_eq!(t.step(at(3480), 0, Event::Tick), vec![mint(t.attempt())]);
    assert_eq!(t.state(), &State::Refreshing { expires: at(3600), deadline: at(3490) });
    assert_eq!(t.usable(at(3481)), Some(Some(at(3600))));
    let actions = t.step(at(3482), 0, Event::Minted { attempt: t.attempt(), expires: Some(at(7200)) });
    assert_eq!(actions, vec![Action::Drop, Action::Keep], "the old token's bytes are forgotten, the new held");
    assert_eq!(t.state(), &State::Fresh { expires: Some(at(7200)) });
}

#[test]
fn a_failed_refresh_keeps_the_token_and_retries_before_it_dies() {
    let mut t = fresh_until(3600);
    t.step(at(3480), 0, Event::Tick);
    t.step(
        at(3481),
        0,
        Event::MintFailed { attempt: t.attempt(), why: "ladond busy".into(), failure: MintFailure::Transient },
    );
    assert_eq!(t.state(), &State::Expiring { expires: at(3600), until: at(3483) });
    assert_eq!(t.step(at(3483), 0, Event::Tick), vec![mint(t.attempt())]);
}

#[test]
fn a_transient_mint_failure_waits_on_backoff() {
    let mut t = token();
    t.step(at(0), 0, Event::Need);
    t.step(
        at(1),
        0,
        Event::MintFailed { attempt: t.attempt(), why: "timeout".into(), failure: MintFailure::Transient },
    );
    assert_eq!(t.state(), &State::Waiting { until: at(3) });
    assert_eq!(t.step(at(3), 0, Event::Tick), vec![mint(t.attempt())]);
    t.step(
        at(4),
        0,
        Event::MintFailed { attempt: t.attempt(), why: "timeout".into(), failure: MintFailure::Transient },
    );
    assert_eq!(t.state(), &State::Waiting { until: at(8) }, "the second waits longer");
}

#[test]
fn an_unanswered_mint_is_transient() {
    let mut t = token();
    t.step(at(0), 0, Event::Need);
    t.step(at(10), 0, Event::Tick);
    assert_eq!(t.state(), &State::Waiting { until: at(12) });
}

#[test]
fn a_refused_mint_is_said_and_never_retried_until_cleared() {
    let mut t = token();
    t.step(at(0), 0, Event::Need);
    let actions = t.step(
        at(1),
        0,
        Event::MintFailed {
            attempt: t.attempt(),
            why: "no grant for this product".into(),
            failure: MintFailure::Refused,
        },
    );
    assert_eq!(actions, vec![Action::Say { why: "no grant for this product".into() }]);
    assert_eq!(t.step(at(2), 0, Event::Need), vec![], "never blind");
    assert_eq!(t.step(at(99), 0, Event::Tick), vec![]);
    t.step(at(100), 0, Event::Cleared);
    assert_eq!(t.step(at(100), 0, Event::Need), vec![mint(t.attempt())]);
}

#[test]
fn a_rejected_token_is_dropped_and_minted_once_more() {
    let mut t = fresh_until(3600);
    assert_eq!(t.step(at(5), 0, Event::Rejected), vec![Action::Drop, mint(t.attempt())]);
    t.step(at(6), 0, Event::Minted { attempt: t.attempt(), expires: Some(at(3700)) });
    let actions = t.step(at(7), 0, Event::Rejected);
    assert_eq!(actions[0], Action::Drop);
    assert!(matches!(t.state(), State::Refused { .. }), "a second rejection of a fresh mint: {:?}", t.state());
}

#[test]
fn a_rejection_mid_refresh_never_starts_a_second_mint() {
    let mut t = fresh_until(3600);
    t.step(at(3480), 0, Event::Tick);
    assert_eq!(t.step(at(3481), 0, Event::Rejected), vec![Action::Drop]);
    assert_eq!(t.state(), &State::Minting { deadline: at(3490) });
}

#[test]
fn an_ordinary_refresh_starts_the_rejection_count_again() {
    let mut t = fresh_until(3600);
    t.step(at(5), 0, Event::Rejected);
    t.step(at(6), 0, Event::Minted { attempt: t.attempt(), expires: Some(at(3600)) });
    t.step(at(3480), 0, Event::Tick);
    t.step(at(3481), 0, Event::Minted { attempt: t.attempt(), expires: Some(at(7200)) });
    t.step(at(3500), 0, Event::Rejected);
    assert!(matches!(t.state(), State::Minting { .. }), "one more mint, not refused: {:?}", t.state());
}

/// M's [short-refresh-keeps-dead-bytes] (m/65402): the host holds the new bytes once the old are dropped, so
/// usable() never promises past the new token's expiry.
#[test]
fn a_refresh_answered_short_never_promises_past_the_new_tokens_expiry() {
    let mut t = fresh_until(3600);
    t.step(at(3480), 0, Event::Tick);
    t.step(at(3481), 0, Event::Minted { attempt: t.attempt(), expires: Some(at(3540)) });
    assert_eq!(t.usable(at(3500)), Some(Some(at(3540))), "the new token's expiry, not the dropped one's");
    assert_eq!(t.usable(at(3511)), None);
}

/// M's should [remint-flag]: a token used fine after a rejection's re-mint gets one more re-mint on a later
/// rejection, not a refusal (jira's token has no expiry, so no refresh would clear it).
#[test]
fn a_token_used_fine_after_a_remint_is_reminted_again_on_a_later_rejection() {
    let mut t = token();
    t.step(at(0), 0, Event::Need);
    t.step(at(1), 0, Event::Minted { attempt: t.attempt(), expires: None });
    t.step(at(2), 0, Event::Rejected);
    t.step(at(3), 0, Event::Minted { attempt: t.attempt(), expires: None });
    t.step(at(4), 0, Event::Used);
    t.step(at(90_000), 0, Event::Rejected);
    assert!(matches!(t.state(), State::Minting { .. }), "{:?}", t.state());
}

#[test]
fn a_short_answer_is_held_and_minted_again_on_backoff_never_at_once() {
    let mut t = token();
    t.step(at(0), 0, Event::Need);
    t.step(at(1), 0, Event::Minted { attempt: t.attempt(), expires: Some(at(101)) });
    assert_eq!(t.state(), &State::Expiring { expires: at(101), until: at(3) });
    assert_eq!(t.step(at(1), 0, Event::Tick), vec![], "not at once");
}

#[test]
fn every_order_of_events_keeps_the_invariants_and_one_mint_in_flight() {
    // Each answer comes twice: naming the mint in flight, and naming the one before it (a late answer from a mint the
    // machine gave up on), which is never taken, so it changes nothing.
    fn events(t: &Token) -> Vec<(Event, bool)> {
        let mut all =
            vec![(Event::Need, false), (Event::Rejected, false), (Event::Cleared, false), (Event::Tick, false)];
        for (attempt, stale) in [(t.attempt(), false), (t.attempt().wrapping_sub(1), true)] {
            all.extend([
                (Event::Minted { attempt, expires: Some(at(4000)) }, stale),
                (Event::Minted { attempt, expires: Some(at(150)) }, stale),
                (Event::Minted { attempt, expires: None }, stale),
                (Event::MintFailed { attempt, why: "busy".into(), failure: MintFailure::Transient }, stale),
                (Event::MintFailed { attempt, why: "no grant".into(), failure: MintFailure::Refused }, stale),
            ]);
        }
        all
    }
    fn in_flight(t: &Token) -> bool {
        matches!(t.state(), State::Minting { .. } | State::Refreshing { .. })
    }
    fn walk(t: &Token, now: u64, depth: u32) {
        if depth == 0 {
            return;
        }
        for (event, stale) in events(t) {
            for jump in [1, 200, 3600] {
                let mut next = t.clone();
                let was = in_flight(&next);
                let actions = next.step(at(now + jump), 0, event.clone());
                assert_eq!(next.check(), Ok(()));
                if stale {
                    assert!(actions.is_empty() && next.state() == t.state(), "a stale answer was taken: {event:?}");
                }
                let mints = actions.iter().filter(|a| matches!(a, Action::Mint { .. })).count();
                assert!(mints <= 1, "{actions:?}");
                assert!(!(was && mints == 1), "a mint started while one was in flight: {event:?}");
                if let Some(Some(expires)) = next.usable(at(now + jump)) {
                    assert!(expires >= at(now + jump).plus(SEC * 30), "usable under min_life");
                }
                walk(&next, now + jump, depth - 1);
            }
        }
    }
    walk(&token(), 0, 4);
}

/// The race the host's rows found (anemnez-connector-host's a_mint_that_never_answers…, hung under load): the machine's
/// own Minting deadline passes first and it waits on Backoff, a newer mint starts, and only then does the host's bound
/// on the first mint end it. That late failure names the first mint, so the newer one in flight is never read as
/// failed, and its own answer is taken.
#[test]
fn a_late_answer_from_a_mint_given_up_on_is_never_read_as_the_newer_ones() {
    let mut t = token();
    assert_eq!(t.step(at(0), 0, Event::Need), vec![mint(1)]);
    t.step(at(10), 0, Event::Tick);
    assert!(matches!(t.state(), State::Waiting { .. }), "{:?}", t.state());
    assert_eq!(t.step(at(12), 0, Event::Tick), vec![mint(2)]);
    let late = t.step(
        at(12),
        0,
        Event::MintFailed { attempt: 1, why: "passed its bound".into(), failure: MintFailure::Transient },
    );
    assert_eq!(late, vec![]);
    assert!(matches!(t.state(), State::Minting { .. }), "the newer mint is still in flight: {:?}", t.state());
    let late_ok = t.step(at(12), 0, Event::Minted { attempt: 1, expires: Some(at(3600)) });
    assert!(!late_ok.contains(&Action::Keep), "nor is a late token taken as the newer one's: {late_ok:?}");
    assert_eq!(t.step(at(13), 0, Event::Minted { attempt: 2, expires: Some(at(3600)) }), vec![Action::Keep]);
    assert_eq!(t.state(), &State::Fresh { expires: Some(at(3600)) });
}

/// A vendor's answer to a mint, read by value (N m/65265): a refusal is never retried, a passing fault always is.
#[test]
fn a_vendors_status_says_refused_or_transient_by_value() {
    for ok in [200, 201, 204] {
        assert_eq!(failure_of_status(ok), None, "{ok}");
    }
    for refused in [400, 401, 403, 404, 409, 422] {
        assert_eq!(failure_of_status(refused), Some(MintFailure::Refused), "{refused}");
    }
    for transient in [408, 429, 500, 502, 503, 504] {
        assert_eq!(failure_of_status(transient), Some(MintFailure::Transient), "{transient}");
    }
}

/// D's should [held-only-if-the-machine-took-it] (m/67755): a Minted the machine takes says Keep; one it doesn't says
/// nothing, so its bytes are never held. The path: the machine's own Minting deadline passes first (it waits on Backoff),
/// and the mint, answered at the edge of its bound, lands after, in Waiting.
#[test]
fn only_a_mint_the_machine_takes_is_kept() {
    let mut t = Token::new(policy()).expect("a policy");
    assert_eq!(t.step(at(0), 0, Event::Need), vec![mint(t.attempt())]);
    assert_eq!(t.step(at(1), 0, Event::Minted { attempt: t.attempt(), expires: Some(at(3600)) }), vec![Action::Keep]);
    let mut t = Token::new(policy()).expect("a policy");
    t.step(at(0), 0, Event::Need);
    t.step(at(10), 0, Event::Tick);
    assert!(matches!(t.state(), State::Waiting { .. }), "{:?}", t.state());
    let late = t.step(at(10), 0, Event::Minted { attempt: t.attempt(), expires: Some(at(3600)) });
    assert!(!late.contains(&Action::Keep), "a mint the machine didn't take is never held: {late:?}");
    assert!(t.usable(at(10)).is_none(), "and nothing is usable");
}
