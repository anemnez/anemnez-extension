//! token: a credential's life, one machine per binding (CONNECTOR.md §3, approved by D m/65260).
//!
//! The host does Ladon and the vendor (for github, the App JWT exchanged for an installation token, as one mint);
//! this decides when to mint, when a token may be used, and when a failure is said rather than retried. Every instant
//! is Host: the host converts a vendor's wall-time expiry once, at receipt (rule 3).

use std::time::Duration;

use anemnez_clock::{Backoff, Host};

/// How a binding's token is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenPolicy {
    /// Refresh this long before expiry.
    pub lead: Duration,
    /// A token with less than this left is never handed to a call.
    pub min_life: Duration,
    /// One mint's bound.
    pub mint_bound: Duration,
    pub backoff: Backoff,
    /// The signed JWT's ttl when the mint goes through Ladon's `jwt` edge, whose cache may answer a mint again with a
    /// life as short as `ttl/2 − 60 s` (N); `None` for a credential with no such re-answer.
    pub jwt_ttl: Option<Duration>,
}

/// A policy that would loop, said by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PolicyError {
    /// `lead + min_life` reaches the re-answered floor `ttl/2 − 60 s`: a re-answered token would be due on arrival.
    LeadPastReanswerFloor { lead: Duration, min_life: Duration, floor: Duration },
}

impl TokenPolicy {
    /// Refused unless `lead + min_life < ttl/2 − 60 s` (CONNECTOR.md §3).
    pub fn check(&self) -> Result<(), PolicyError> {
        if let Some(ttl) = self.jwt_ttl {
            let floor = (ttl / 2).saturating_sub(Duration::from_secs(60));
            if self.lead + self.min_life >= floor {
                return Err(PolicyError::LeadPastReanswerFloor { lead: self.lead, min_life: self.min_life, floor });
            }
        }
        Ok(())
    }
}

/// Why a mint failed, as the host read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MintFailure {
    /// Retried on Backoff.
    Transient,
    /// Named (a grant missing, a key gone): never retried until the cause is fixed.
    Refused,
}

/// What a vendor's HTTP status says of a mint, read by value (N m/65265 for the vendor half): `None` for a 2xx, which
/// the minter reads on. 401, 403 and 404 are Refused: the credential, the grant or the installation is wrong or gone, and
/// a retry sends the same thing. 408, 429 and every 5xx are Transient. Any other answer is Refused, said with its status:
/// a request the vendor won't take is fixed by a change, never by asking again.
pub fn failure_of_status(status: u16) -> Option<MintFailure> {
    match status {
        200..=299 => None,
        408 | 429 | 500..=599 => Some(MintFailure::Transient),
        _ => Some(MintFailure::Refused),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A call wants a token.
    Need,
    /// Mint `attempt` answered: the token's expiry in Host, or none for a credential that doesn't expire.
    Minted {
        attempt: u64,
        expires: Option<Host>,
    },
    /// Mint `attempt` failed, or passed the host's bound on it.
    MintFailed {
        attempt: u64,
        why: String,
        failure: MintFailure,
    },
    /// The vendor answered 401 to the token we hold.
    Rejected,
    /// The cause of a refusal was fixed (a config or grant change): a `Need` may mint again.
    Cleared,
    /// A call with the held token was answered without a rejection: a rejection's re-mint has proved good, so a
    /// later rejection gets one more re-mint (M's should, m/65402).
    Used,
    Tick,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Start mint `attempt`, bounded by `bound`; its answer comes back as `Minted` or `MintFailed` naming `attempt`.
    Mint { bound: Duration, attempt: u64 },
    /// Forget the token's bytes; the host zeroes them.
    Drop,
    /// Hold the bytes of the mint that just answered: emitted only when this step took that `Minted`, so a mint the
    /// machine didn't take (one that lands after the machine refused) is never held (D's should
    /// [held-only-if-the-machine-took-it], m/67755). After a `Drop` in the same step, the new bytes replace the old.
    Keep,
    /// Say why minting stopped, once (rule 15).
    Say { why: String },
}

/// Where a binding's token stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Absent,
    Minting {
        deadline: Host,
    },
    /// Held. `expires: None` doesn't expire (jira's API token): Fresh until rejected.
    Fresh {
        expires: Option<Host>,
    },
    /// Held and still usable, a refresh failed or came back short: minting again at `until`.
    Expiring {
        expires: Host,
        until: Host,
    },
    /// Held and still usable, a new mint in flight.
    Refreshing {
        expires: Host,
        deadline: Host,
    },
    /// None held; minting again at `until`.
    Waiting {
        until: Host,
    },
    Refused {
        why: String,
    },
}

/// The token machine.
#[derive(Clone, Debug)]
pub struct Token {
    policy: TokenPolicy,
    state: State,
    /// Transient failures and short mints in a row, for the Backoff.
    streak: u32,
    /// The last mint answered a rejection: a second rejection of it is a refusal.
    reminted_after_rejection: bool,
    /// The number of the last mint started. Only an answer naming it is taken: an answer from a mint the machine
    /// already gave up on (its deadline passed first, and a newer mint is in flight) is out of turn, never read as the
    /// newer one's (the host's bound and the machine's deadline can pass in either order).
    attempt: u64,
}

impl Token {
    /// A binding's machine, `Absent`. Refused when the policy would loop.
    pub fn new(policy: TokenPolicy) -> Result<Token, PolicyError> {
        policy.check()?;
        Ok(Token { policy, state: State::Absent, streak: 0, reminted_after_rejection: false, attempt: 0 })
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// The number of the last mint started (0 before the first).
    pub fn attempt(&self) -> u64 {
        self.attempt
    }

    /// The expiry of a token a call may take at `now`: at least `min_life` left, or none.
    pub fn usable(&self, now: Host) -> Option<Option<Host>> {
        let expires = match self.state {
            State::Fresh { expires } => expires,
            State::Expiring { expires, .. } | State::Refreshing { expires, .. } => Some(expires),
            State::Absent | State::Minting { .. } | State::Waiting { .. } | State::Refused { .. } => return None,
        };
        match expires {
            None => Some(None),
            Some(at) if at >= now.plus(self.policy.min_life) => Some(Some(at)),
            Some(_) => None,
        }
    }

    /// When this machine next needs a `Tick`.
    pub fn deadline(&self) -> Option<Host> {
        match self.state {
            State::Minting { deadline } => Some(deadline),
            State::Fresh { expires } => expires.map(|at| self.refresh_at(at)),
            State::Expiring { until, .. } | State::Waiting { until } => Some(until),
            State::Refreshing { deadline, expires } => Some(deadline.min(expires)),
            State::Absent | State::Refused { .. } => None,
        }
    }

    fn refresh_at(&self, expires: Host) -> Host {
        Host::from_wire_nanos(expires.nanos().saturating_sub(nanos(self.policy.lead)))
    }

    /// One event at `now`, with the host's random draw for the Backoff.
    pub fn step(&mut self, now: Host, jitter: u32, event: Event) -> Vec<Action> {
        let mut actions = Vec::new();
        match (self.state.clone(), event) {
            (State::Absent, Event::Need) => self.mint(&mut actions, now, None),
            (State::Minting { .. }, Event::Minted { attempt, expires }) if attempt == self.attempt => {
                actions.push(Action::Keep);
                self.minted(now, jitter, expires);
            }
            (State::Refreshing { .. }, Event::Minted { attempt, expires }) if attempt == self.attempt => {
                // The old bytes are dropped and the host holds the new: the state says the new expiry, short or not,
                // so usable() never promises past what the host holds (M's must, m/65402).
                actions.push(Action::Drop);
                actions.push(Action::Keep);
                self.minted(now, jitter, expires);
            }
            (State::Minting { .. }, Event::MintFailed { attempt, why, failure }) if attempt == self.attempt => {
                match failure {
                    MintFailure::Transient => self.wait(now, jitter, None),
                    MintFailure::Refused => self.refuse(&mut actions, why),
                }
            }
            (State::Refreshing { expires, .. }, Event::MintFailed { attempt, why, failure })
                if attempt == self.attempt =>
            {
                match failure {
                    MintFailure::Transient => self.wait(now, jitter, Some(expires)),
                    MintFailure::Refused => {
                        actions.push(Action::Drop);
                        self.refuse(&mut actions, why);
                    }
                }
            }
            (State::Minting { deadline }, Event::Tick) if now >= deadline => self.wait(now, jitter, None),
            (State::Refreshing { expires, deadline }, Event::Tick) if now >= expires || now >= deadline => {
                if now >= expires {
                    actions.push(Action::Drop);
                    self.state = State::Minting { deadline };
                    if now >= deadline {
                        self.wait(now, jitter, None);
                    }
                } else {
                    self.wait(now, jitter, Some(expires));
                }
            }
            (State::Fresh { expires: Some(expires) }, Event::Tick) if now >= self.refresh_at(expires) => {
                self.mint(&mut actions, now, Some(expires));
            }
            (State::Expiring { expires, until }, Event::Tick) if now >= until || now >= expires => {
                if now >= expires {
                    actions.push(Action::Drop);
                    self.mint(&mut actions, now, None);
                } else {
                    self.mint(&mut actions, now, Some(expires));
                }
            }
            (State::Waiting { until }, Event::Tick) if now >= until => self.mint(&mut actions, now, None),
            (State::Fresh { .. } | State::Expiring { .. } | State::Refreshing { .. }, Event::Rejected) => {
                actions.push(Action::Drop);
                if self.reminted_after_rejection {
                    self.refuse(&mut actions, "the vendor rejected a token freshly minted after a rejection".into());
                } else if let State::Refreshing { deadline, .. } = self.state {
                    // A mint is already in flight: it answers the rejection; never a second (one in flight).
                    self.state = State::Minting { deadline };
                    self.reminted_after_rejection = true;
                } else {
                    self.mint(&mut actions, now, None);
                    self.reminted_after_rejection = true;
                }
            }
            (State::Fresh { .. } | State::Expiring { .. } | State::Refreshing { .. }, Event::Used) => {
                self.reminted_after_rejection = false;
            }
            (State::Refused { .. }, Event::Cleared) => {
                self.state = State::Absent;
                self.streak = 0;
                self.reminted_after_rejection = false;
            }
            // Out of turn for its state, and nothing to do: a second Need while minting or held, a tick before its
            // deadline, a late answer to a mint already given up on (in any state, a newer mint's in flight included),
            // a rejection with nothing held.
            (
                State::Absent
                | State::Minting { .. }
                | State::Fresh { .. }
                | State::Expiring { .. }
                | State::Refreshing { .. }
                | State::Waiting { .. }
                | State::Refused { .. },
                Event::Need
                | Event::Minted { .. }
                | Event::MintFailed { .. }
                | Event::Rejected
                | Event::Cleared
                | Event::Used
                | Event::Tick,
            ) => {}
        }
        debug_assert!(self.check().is_ok(), "{:?}", self.check());
        actions
    }

    /// Start a mint; `held` is the expiry of a token still held through it.
    fn mint(&mut self, actions: &mut Vec<Action>, now: Host, held: Option<Host>) {
        // Every mint but the one a rejection asks for (set by its caller after this) starts the count again.
        self.reminted_after_rejection = false;
        let deadline = now.plus(self.policy.mint_bound);
        self.state = match held {
            Some(expires) => State::Refreshing { expires, deadline },
            None => State::Minting { deadline },
        };
        self.attempt = self.attempt.wrapping_add(1);
        actions.push(Action::Mint { bound: self.policy.mint_bound, attempt: self.attempt });
    }

    fn minted(&mut self, now: Host, jitter: u32, expires: Option<Host>) {
        match expires {
            Some(at) if at <= now.plus(self.policy.lead + self.policy.min_life) => {
                // Shorter than the policy allows (a re-answer under the floor): held, and minted again on Backoff,
                // never at once, so a short answer can't loop.
                let until = now.plus(self.policy.backoff.next_delay(self.streak, jitter)).min(at);
                self.streak = self.streak.saturating_add(1);
                self.state = State::Expiring { expires: at, until };
            }
            Some(_) | None => {
                self.streak = 0;
                self.state = State::Fresh { expires };
            }
        }
    }

    /// A transient failure: wait on Backoff, keeping a token still held.
    fn wait(&mut self, now: Host, jitter: u32, held: Option<Host>) {
        let until = now.plus(self.policy.backoff.next_delay(self.streak, jitter));
        self.streak = self.streak.saturating_add(1);
        self.state = match held {
            Some(expires) if expires > now => State::Expiring { expires, until: until.min(expires) },
            Some(_) | None => State::Waiting { until },
        };
    }

    fn refuse(&mut self, actions: &mut Vec<Action>, why: String) {
        actions.push(Action::Say { why: why.clone() });
        self.state = State::Refused { why };
    }

    /// The invariants (CONNECTOR.md §3), for the proofs.
    pub fn check(&self) -> Result<(), String> {
        self.policy.check().map_err(|e| format!("{e:?}"))?;
        match &self.state {
            State::Expiring { expires, until } if until > expires => {
                Err(format!("Expiring mints again at {until:?}, after its token dies at {expires:?}"))
            }
            State::Absent
            | State::Minting { .. }
            | State::Fresh { .. }
            | State::Expiring { .. }
            | State::Refreshing { .. }
            | State::Waiting { .. }
            | State::Refused { .. } => Ok(()),
        }
    }
}

fn nanos(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}

#[cfg(test)]
#[path = "token_tests.rs"]
mod tests;
