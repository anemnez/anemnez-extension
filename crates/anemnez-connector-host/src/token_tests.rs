//! The token host's rows: a scripted minter (never a vendor, never Ladon), every bound on a ManualClock, never a
//! sleep. The machine's own transitions are proven in anemnez-connector; these prove the host runs it as the machine
//! says: one mint at a time, every mint bounded, the deadline re-armed, and every caller answered by value. A row
//! waits only on events, through the clock's one bounded wait (SHARED row 5), so a broken host fails it by name.

use std::collections::VecDeque;
use std::sync::Mutex;

use anemnez_clock::{Backoff, ManualClock, Woke};
use tokio::sync::watch;

use super::*;

const SEC: Duration = Duration::from_secs(1);

fn policy() -> TokenPolicy {
    TokenPolicy {
        lead: SEC * 120,
        min_life: SEC * 30,
        mint_bound: SEC * 10,
        backoff: Backoff { initial: SEC * 2, factor: 2, max: SEC * 60, jitter_permille: 0 },
        jwt_ttl: Some(SEC * 600),
    }
}

enum Step {
    Answer(MintAnswer),
    Hang,
}

fn minted(token: &str, life: u32) -> Step {
    Step::Answer(MintAnswer::Minted { secret: Secret::new(token.into()), expires_in: Some(SEC * life) })
}

fn failed(failure: MintFailure) -> Step {
    Step::Answer(MintAnswer::Failed { why: "the installation's grant was revoked".into(), failure })
}

struct Scripted {
    script: Mutex<VecDeque<Step>>,
    /// How many times the host asked for a mint, as an event a row can wait on.
    calls: watch::Sender<usize>,
    /// Hung mints whose futures were dropped: the host ended them. An event a row waits on, since nothing the row
    /// waits on orders the old mint's drop before the retry's answer (E m/82748).
    ended: Arc<watch::Sender<usize>>,
}

/// Counts a hung mint's future when it is dropped.
struct Ends(Arc<watch::Sender<usize>>);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.send_modify(|n| *n += 1);
    }
}

impl Scripted {
    fn of(steps: Vec<Step>) -> Arc<Scripted> {
        Arc::new(Scripted {
            script: Mutex::new(steps.into()),
            calls: watch::channel(0).0,
            ended: Arc::new(watch::channel(0).0),
        })
    }

    fn calls(&self) -> usize {
        *self.calls.borrow()
    }
}

impl Minter for Scripted {
    fn mint(&self) -> Pin<Box<dyn Future<Output = MintAnswer> + Send + '_>> {
        let step = self.script.lock().expect("the script").pop_front();
        self.calls.send_modify(|n| *n += 1);
        match step {
            Some(Step::Answer(answer)) => Box::pin(async move { answer }),
            Some(Step::Hang) | None => {
                let ends = Ends(Arc::clone(&self.ended));
                Box::pin(async move {
                    let _ends = ends;
                    std::future::pending().await
                })
            }
        }
    }
}

fn start(clock: &ManualClock, minter: &Arc<Scripted>) -> Tokens {
    Tokens::start(policy(), Arc::clone(minter) as Arc<dyn Minter>, clock.clock()).expect("a policy under the floor")
}

/// What `work` comes to, awaited through the clock's bounded wait on its own end (never a timer): the host answers
/// from other tasks, so a broken one fails the row as a named hang rather than hanging it.
async fn within<T>(clock: &ManualClock, what: &str, work: impl Future<Output = T> + Send + 'static) -> T
where
    T: Clone + Send + Sync + 'static,
{
    let (tx, rx) = watch::channel(None);
    tokio::spawn(async move {
        let _ = tx.send(Some(work.await));
    });
    clock
        .clock()
        .until_event(
            what,
            || {
                let mut next = rx.clone();
                async move { if next.changed().await.is_ok() { Woke::Again } else { Woke::Closed } }
            },
            || {
                let got = rx.borrow().clone();
                async move { got.ok_or("no answer yet") }
            },
        )
        .await
}

/// A token from the host, waited on as an event.
async fn get(clock: &ManualClock, tokens: &Tokens, bound: Duration) -> Result<Secret, Unavailable> {
    let tokens = tokens.clone();
    within(clock, "the host's answer", async move { tokens.get(bound).await }).await
}

/// Until the host has asked the minter `calls` times, by the minter's own event.
async fn until_calls(clock: &ManualClock, minter: &Scripted, calls: usize) {
    let seen = minter.calls.subscribe();
    clock
        .clock()
        .until_event(
            "the host's mints",
            || {
                let mut next = seen.clone();
                async move { if next.changed().await.is_ok() { Woke::Again } else { Woke::Closed } }
            },
            || {
                let asked = *seen.borrow();
                async move { if asked >= calls { Ok(()) } else { Err(asked) } }
            },
        )
        .await;
}

/// Until `n` hung mints have been ended, by the drop's own event: a spawned task's effect is waited on by value, never
/// asserted at once (E m/82748).
async fn until_ended(clock: &ManualClock, minter: &Scripted, n: usize) {
    let seen = minter.ended.subscribe();
    clock
        .clock()
        .until_event(
            "the hung mints ended",
            || {
                let mut next = seen.clone();
                async move { if next.changed().await.is_ok() { Woke::Again } else { Woke::Closed } }
            },
            || {
                let ended = *seen.borrow();
                async move { if ended >= n { Ok(()) } else { Err(ended) } }
            },
        )
        .await;
}

/// What the host holds once `pick` finds it, awaited on the host's own publication (never a count of parked timers:
/// E's ask token-rows-park-by-state).
async fn until_seen<T: std::fmt::Debug>(
    clock: &ManualClock,
    tokens: &Tokens,
    what: &str,
    pick: impl Fn(&Seen) -> Option<T>,
) -> T {
    let seen = tokens.seen();
    clock
        .clock()
        .until_event(
            what,
            || {
                let mut next = seen.clone();
                async move { if next.changed().await.is_ok() { Woke::Again } else { Woke::Closed } }
            },
            || {
                let now = seen.borrow().clone();
                let picked = pick(&now);
                async move { picked.ok_or(now) }
            },
        )
        .await
}

/// The machine's backoff instant, once it waits on one.
async fn until_waiting(clock: &ManualClock, tokens: &Tokens) -> Host {
    until_seen(clock, tokens, "the machine waiting on its backoff", |s| {
        if let State::Waiting { until } = s.state { Some(until) } else { None }
    })
    .await
}

/// Until the host holds `n` waiting callers: each one's bound was fixed before the host saw it.
async fn until_waiters(clock: &ManualClock, tokens: &Tokens, n: usize) {
    until_seen(clock, tokens, "the host's waiting callers", |s| (s.waiters >= n).then_some(())).await;
}

/// The Host instant `at`, as a duration from the manual clock's now.
fn until(clock: &ManualClock, at: Host) -> Duration {
    Duration::from_nanos(at.nanos().saturating_sub(clock.clock().now_host().nanos()))
}

/// An ask left running while the row moves the clock: started now, its answer read with [`answer`].
fn ask(tokens: &Tokens, bound: Duration) -> tokio::task::JoinHandle<Result<Secret, Unavailable>> {
    let tokens = tokens.clone();
    tokio::spawn(async move { tokens.get(bound).await })
}

async fn answer(
    clock: &ManualClock,
    asked: tokio::task::JoinHandle<Result<Secret, Unavailable>>,
) -> Result<Secret, Unavailable> {
    within(clock, "the ask's answer", async move { asked.await.expect("the ask's task") }).await
}

fn token(got: Result<Secret, Unavailable>) -> String {
    got.expect("a token").expose().to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn callers_asking_at_once_share_one_mint() {
    let clock = ManualClock::new();
    let minter = Scripted::of(vec![minted("t1", 3600)]);
    let tokens = start(&clock, &minter);
    let three = tokens.clone();
    let (a, b, c) = within(&clock, "three callers", async move {
        tokio::join!(three.get(SEC * 10), three.get(SEC * 10), three.get(SEC * 10))
    })
    .await;
    assert_eq!([token(a), token(b), token(c)], ["t1", "t1", "t1"]);
    assert_eq!(minter.calls(), 1, "one mint for every caller");
    assert_eq!(token(get(&clock, &tokens, SEC).await), "t1", "a held token is handed out without a mint");
    assert_eq!(minter.calls(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_is_said_to_every_caller_and_nothing_mints_until_cleared() {
    let clock = ManualClock::new();
    let minter = Scripted::of(vec![failed(MintFailure::Refused), minted("t1", 3600)]);
    let tokens = start(&clock, &minter);
    let refused = Unavailable::Refused { why: "the installation's grant was revoked".into() };
    assert_eq!(get(&clock, &tokens, SEC * 10).await.map(|_| ()), Err(refused.clone()));
    assert_eq!(get(&clock, &tokens, SEC * 10).await.map(|_| ()), Err(refused), "said again, never retried");
    assert_eq!(minter.calls(), 1);
    tokens.cleared();
    assert_eq!(token(get(&clock, &tokens, SEC * 10).await), "t1", "a cleared refusal mints again");
    assert_eq!(minter.calls(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_transient_failure_is_retried_on_the_backoff() {
    let clock = ManualClock::new();
    let minter = Scripted::of(vec![failed(MintFailure::Transient), minted("t1", 3600)]);
    let tokens = start(&clock, &minter);
    let asked = ask(&tokens, SEC * 30);
    // The machine has taken the failure and waits on its backoff: advance exactly to it, never by a timer count.
    let backoff = until_waiting(&clock, &tokens).await;
    assert_eq!(until(&clock, backoff), SEC * 2, "the first backoff");
    clock.advance(until(&clock, backoff)).await;
    assert_eq!(token(answer(&clock, asked).await), "t1");
    assert_eq!(minter.calls(), 2, "the failure, then the retry");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mint_that_never_answers_passes_its_bound_and_is_retried() {
    let clock = ManualClock::new();
    let minter = Scripted::of(vec![Step::Hang, minted("t1", 3600)]);
    let tokens = start(&clock, &minter);
    let asked = ask(&tokens, SEC * 60);
    // The mint is in flight (its 10 s bound fixed as it started), and the machine is Minting until its deadline.
    until_calls(&clock, &minter, 1).await;
    let deadline = until_seen(&clock, &tokens, "the machine minting", |s| {
        if let State::Minting { deadline } = s.state { Some(deadline) } else { None }
    })
    .await;
    clock.advance(until(&clock, deadline)).await;
    // Then the backoff, from when the machine took the bound's passing.
    let backoff = until_waiting(&clock, &tokens).await;
    clock.advance(until(&clock, backoff)).await;
    assert_eq!(token(answer(&clock, asked).await), "t1");
    assert_eq!(minter.calls(), 2, "the hung mint ended at its bound, then one retry");
    // The hung mint's own task ends it, never left running. Its drop is ordered by nothing the row waited on, so it is
    // waited on by value, bounded by progress. SEEN RED asserted at once, with the drop's count deferred a yield.
    until_ended(&clock, &minter, 1).await;
    assert_eq!(*minter.ended.borrow(), 1, "exactly the one hung mint was ended");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_caller_with_no_token_by_its_bound_is_told_not_yet() {
    let clock = ManualClock::new();
    let minter = Scripted::of(vec![Step::Hang]);
    let tokens = start(&clock, &minter);
    let asked = ask(&tokens, SEC);
    until_calls(&clock, &minter, 1).await;
    until_waiters(&clock, &tokens, 1).await;
    clock.advance(SEC).await;
    assert_eq!(answer(&clock, asked).await.map(|_| ()), Err(Unavailable::NotYet));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_is_refreshed_before_it_expires_and_serves_while_the_refresh_is_in_flight() {
    let clock = ManualClock::new();
    let minter = Scripted::of(vec![minted("t1", 600), Step::Hang]);
    let tokens = start(&clock, &minter);
    assert_eq!(token(get(&clock, &tokens, SEC * 10).await), "t1");
    // Its refresh is due at 600 − 120 s.
    clock.advance(SEC * 481).await;
    until_calls(&clock, &minter, 2).await;
    assert_eq!(
        token(get(&clock, &tokens, SEC).await),
        "t1",
        "the held token still serves while its refresh is in flight"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_with_less_than_its_min_life_left_is_never_handed_out() {
    let clock = ManualClock::new();
    let minter = Scripted::of(vec![minted("t1", 600), Step::Hang]);
    let tokens = start(&clock, &minter);
    assert_eq!(token(get(&clock, &tokens, SEC * 10).await), "t1");
    // 580 s on, 20 s are left: under the 30 s min_life, with the refresh hung.
    clock.advance(SEC * 580).await;
    until_calls(&clock, &minter, 2).await;
    let asked = ask(&tokens, SEC);
    until_waiters(&clock, &tokens, 1).await;
    clock.advance(SEC).await;
    assert_eq!(answer(&clock, asked).await.map(|_| ()), Err(Unavailable::NotYet));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rejected_token_is_minted_again() {
    let clock = ManualClock::new();
    let minter = Scripted::of(vec![minted("t1", 3600), minted("t2", 3600)]);
    let tokens = start(&clock, &minter);
    assert_eq!(token(get(&clock, &tokens, SEC * 10).await), "t1");
    tokens.rejected();
    assert_eq!(token(get(&clock, &tokens, SEC * 10).await), "t2", "the rejected token is dropped and a new one minted");
    assert_eq!(minter.calls(), 2);
}

/// The machine's Drop: a rejected token's bytes leave the host at once, not when a new one replaces them.
#[tokio::test(flavor = "multi_thread")]
async fn a_rejected_tokens_bytes_are_dropped_at_once() {
    let clock = ManualClock::new();
    let minter = Scripted::of(vec![minted("t1", 3600), Step::Hang]);
    let tokens = start(&clock, &minter);
    let t1 = get(&clock, &tokens, SEC * 10).await.expect("a token");
    let host_copy = Arc::downgrade(&t1.0);
    drop(t1);
    tokens.rejected();
    until_calls(&clock, &minter, 2).await;
    assert!(host_copy.upgrade().is_none(), "the host still held the rejected token's bytes");
}

#[test]
fn a_secret_never_prints() {
    assert_eq!(format!("{:?}", Secret::new("ghs_abc".into())), "Secret(..)");
}
