//! The token machine's host (CONNECTOR.md §3; the machine is `anemnez_connector::token`, approved by D m/65260).
//!
//! One [`Tokens`] per binding. A vendor's [`Minter`] does the mint (for github, Ladon signs the App JWT and the egress
//! client exchanges it for an installation token; for jira, the API token is read through Ladon). This host only runs
//! the machine: it feeds it events, starts each `Mint` as its own task so no mint holds the loop (rule 1), bounds every
//! mint by the action's bound on the injected clock (rule 4), and wakes at the machine's deadline. When a token may be
//! used, when to mint, and when a failure is said instead of retried are all the kernel's.
//!
//! A vendor gives a token's life as wall time; the minter converts it once, at receipt, to `expires_in`, and this host
//! anchors that on Host time (rule 3).

use std::collections::hash_map::RandomState;
use std::fmt;
use std::future::Future;
use std::hash::BuildHasher;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use anemnez_clock::{Clock, Host, Mono};
use anemnez_connector::token::{Action, Event, MintFailure, PolicyError, State, Token, TokenPolicy};
use tokio::sync::{mpsc, oneshot, watch};
use zeroize::Zeroizing;

/// A token's bytes: cloned cheaply, zeroed when the last copy drops, never printed.
#[derive(Clone)]
pub struct Secret(Arc<Zeroizing<String>>);

impl Secret {
    #[must_use]
    pub fn new(bytes: String) -> Secret {
        Secret(Arc::new(Zeroizing::new(bytes)))
    }

    /// The bytes, for the one header that carries them.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// What one mint came to, as the vendor's minter read it.
#[derive(Debug)]
pub enum MintAnswer {
    /// A token, and how long it lives from its receipt (none: it doesn't expire).
    Minted { secret: Secret, expires_in: Option<Duration> },
    /// No token: why, and whether a retry can help ([`anemnez_connector::token::failure_of_status`] reads a status).
    Failed { why: String, failure: MintFailure },
}

/// A vendor's mint. It is called only when the machine says so, and never twice at once for one binding.
pub trait Minter: Send + Sync + 'static {
    fn mint(&self) -> Pin<Box<dyn Future<Output = MintAnswer> + Send + '_>>;
}

/// Why no token was handed out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unavailable {
    /// Minting stopped on a refusal, said with its cause; it mints again after [`Tokens::cleared`].
    Refused { why: String },
    /// No usable token within the caller's bound (a mint in flight, or a retry waiting on its backoff).
    NotYet,
    /// The host's loop has ended.
    Stopped,
}

impl Unavailable {
    /// What to do about it (rule 15).
    #[must_use]
    pub fn fix(&self) -> String {
        match self {
            Unavailable::Refused { why } => {
                format!("{why}: fix the grant, key or binding, then the host's owner clears it")
            }
            Unavailable::NotYet => "ask again: a mint is in flight or waiting on its backoff".into(),
            Unavailable::Stopped => "the binding's token host stopped: restart the product".into(),
        }
    }
}

enum Msg {
    Get(oneshot::Sender<Result<Secret, Unavailable>>),
    Rejected,
    Used,
    Cleared,
}

/// What the host loop holds after each step: the machine's state and the callers waiting on it. Published so a proof
/// waits on the state it means, never on a count of parked timers (E's ask token-rows-park-by-state).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub state: State,
    pub waiters: usize,
}

/// One binding's tokens: a handle to its host loop. Dropping every handle ends the loop.
#[derive(Clone)]
pub struct Tokens {
    tx: mpsc::UnboundedSender<Msg>,
    clock: Clock,
    seen: watch::Receiver<Seen>,
}

impl Tokens {
    /// Start the binding's host loop on the current tokio runtime. Refused when the policy would loop.
    ///
    /// # Errors
    /// The policy's own refusal ([`TokenPolicy::check`]).
    pub fn start(policy: TokenPolicy, minter: Arc<dyn Minter>, clock: Clock) -> Result<Tokens, PolicyError> {
        let machine = Token::new(policy)?;
        let (tx, rx) = mpsc::unbounded_channel();
        let (seen_tx, seen) = watch::channel(Seen { state: machine.state().clone(), waiters: 0 });
        tokio::spawn(run(machine, minter, clock.clone(), rx, seen_tx));
        Ok(Tokens { tx, clock, seen })
    }

    /// What the host held after its last step, and a receiver to await the next.
    #[must_use]
    pub fn seen(&self) -> watch::Receiver<Seen> {
        self.seen.clone()
    }

    /// A usable token, within `bound` (rule 4).
    ///
    /// # Errors
    /// [`Unavailable`], by name.
    pub async fn get(&self, bound: Duration) -> Result<Secret, Unavailable> {
        // The bound runs from the call, fixed before the host can see it.
        let deadline = self.clock.now_mono() + bound;
        let (reply, answer) = oneshot::channel();
        self.tx.send(Msg::Get(reply)).map_err(|_| Unavailable::Stopped)?;
        match self.clock.timeout_at(deadline, answer).await {
            Ok(Ok(got)) => got,
            Ok(Err(_)) => Err(Unavailable::Stopped),
            Err(_) => Err(Unavailable::NotYet),
        }
    }

    /// The vendor answered 401 to the token a call carried.
    pub fn rejected(&self) {
        let _ = self.tx.send(Msg::Rejected);
    }

    /// A call with the token was answered without a rejection.
    pub fn used(&self) {
        let _ = self.tx.send(Msg::Used);
    }

    /// The cause of a refusal was fixed: the next ask may mint again.
    pub fn cleared(&self) {
        let _ = self.tx.send(Msg::Cleared);
    }
}

/// The host loop: one event at a time into the machine, each action started, the deadline re-armed.
async fn run(
    mut machine: Token,
    minter: Arc<dyn Minter>,
    clock: Clock,
    mut rx: mpsc::UnboundedReceiver<Msg>,
    seen: watch::Sender<Seen>,
) {
    let (done_tx, mut done_rx) = mpsc::unbounded_channel::<(Event, Option<Secret>)>();
    let mut held: Option<Secret> = None;
    // A mint's bytes as they land: held only when the machine's step says Keep, and dropped (zeroed) otherwise.
    let mut landed: Option<Secret>;
    let mut waiters: Vec<oneshot::Sender<Result<Secret, Unavailable>>> = Vec::new();
    let mut draws = Draws::default();
    loop {
        // Armed at an absolute instant, read with the Host now it is measured from: a duration armed later would move
        // the wake by however far the clock went in between (a ManualClock advance, or a host's own delay).
        let wake = machine.deadline().map(|at| {
            let (mono, host) = (clock.now_mono(), clock.now_host());
            mono + Duration::from_nanos(at.nanos().saturating_sub(host.nanos()))
        });
        landed = None;
        let event = tokio::select! {
            msg = rx.recv() => match msg {
                None => return,
                Some(Msg::Get(reply)) => {
                    waiters.push(reply);
                    Event::Need
                }
                Some(Msg::Rejected) => Event::Rejected,
                Some(Msg::Used) => Event::Used,
                Some(Msg::Cleared) => Event::Cleared,
            },
            Some((event, secret)) = done_rx.recv() => {
                landed = secret;
                event
            }
            () = sleep_for(&clock, wake) => Event::Tick,
        };
        let now = clock.now_host();
        for action in machine.step(now, draws.next(), event) {
            match action {
                Action::Mint { bound, attempt } => {
                    let minter = Arc::clone(&minter);
                    let clock = clock.clone();
                    let done = done_tx.clone();
                    tokio::spawn(async move {
                        let answer = clock.timeout(bound, minter.mint()).await;
                        let at = clock.now_host();
                        let said = match answer {
                            Ok(MintAnswer::Minted { secret, expires_in }) => {
                                (Event::Minted { attempt, expires: expires_in.map(|life| at.plus(life)) }, Some(secret))
                            }
                            Ok(MintAnswer::Failed { why, failure }) => {
                                (Event::MintFailed { attempt, why, failure }, None)
                            }
                            Err(_) => (
                                Event::MintFailed {
                                    attempt,
                                    why: format!("the mint passed its bound of {bound:?}"),
                                    failure: MintFailure::Transient,
                                },
                                None,
                            ),
                        };
                        let _ = done.send(said);
                    });
                }
                Action::Drop => held = None,
                Action::Keep => held = landed.take(),
                Action::Say { why } => tracing::warn!(target: "anemnez_connector_host::token", %why, "minting stopped"),
            }
        }
        answer(&machine, now, held.as_ref(), &mut waiters);
        seen.send_replace(Seen { state: machine.state().clone(), waiters: waiters.len() });
    }
}

/// Hand a usable token to every waiter, or the refusal; anyone else keeps waiting (their own bound ends it).
fn answer(
    machine: &Token,
    now: Host,
    held: Option<&Secret>,
    waiters: &mut Vec<oneshot::Sender<Result<Secret, Unavailable>>>,
) {
    let reply: Result<Secret, Unavailable> = match (machine.usable(now), held, machine.state()) {
        (Some(_), Some(secret), _) => Ok(secret.clone()),
        (_, _, State::Refused { why }) => Err(Unavailable::Refused { why: why.clone() }),
        _ => {
            waiters.retain(|w| !w.is_closed());
            return;
        }
    };
    for waiter in waiters.drain(..) {
        let _ = waiter.send(reply.clone());
    }
}

async fn sleep_for(clock: &Clock, wake: Option<Mono>) {
    match wake {
        Some(at) => clock.sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// The host's random draws for the machine's backoff jitter (the kernel takes randomness as an argument).
#[derive(Default)]
struct Draws {
    n: u64,
    seed: RandomState,
}

impl Draws {
    fn next(&mut self) -> u32 {
        self.n += 1;
        #[expect(clippy::cast_possible_truncation, reason = "a draw is any 32 bits of the hash")]
        let draw = self.seed.hash_one(self.n) as u32;
        draw
    }
}

#[cfg(test)]
#[path = "token_tests.rs"]
mod tests;
