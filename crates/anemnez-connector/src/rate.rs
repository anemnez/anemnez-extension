//! rate: when the next request to one vendor account may go (CONNECTOR.md §2).
//!
//! One machine per (binding, bucket), run by the registry's holder alone. The adapter reads the vendor's
//! headers into a [`Signal`]; this decides what they mean. Every wait is capped at `max_wait`, so a bad
//! header never parks the connector for a day, and a held call is an outcome that says when (rule 15).

use std::time::Duration;

use anemnez_clock::{Backoff, Host};

/// How a vendor's limits are waited out. Data, so an adapter states its policy rather than coding a loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RatePolicy {
    /// No wait is longer than this, whatever a vendor asks.
    pub max_wait: Duration,
    /// A secondary limit's wait when the vendor names none, grown by the streak (SHARED row 4).
    pub backoff: Backoff,
}

/// What one answer's headers said, read by the adapter (GitHub: `retry-after`, `x-ratelimit-limit`,
/// `x-ratelimit-remaining`, `x-ratelimit-reset` less the host's wall now, and the secondary limit's 403 or
/// 429; Jira Cloud: its 429 with `Retry-After`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Signal {
    pub retry_after: Option<Duration>,
    pub limit: Option<u64>,
    pub remaining: Option<u64>,
    pub reset_in: Option<Duration>,
    /// A secondary (abuse) limit: every call to the account waits, reads included.
    pub secondary: bool,
}

/// Where the machine stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RateState {
    /// Requests may go.
    Open,
    /// The primary budget is spent until its reset. `capped`: the vendor asked longer than `max_wait`.
    Throttled { until: Host, capped: bool },
    /// A secondary limit, until `until`. `capped` as above.
    Banned { until: Host, capped: bool },
}

/// The answer to "may a request go now?".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    Go,
    /// Not before this instant, and why, so the caller is told when (rule 15).
    Wait {
        until: Host,
        banned: bool,
    },
}

/// The rate machine.
#[derive(Clone, Debug)]
pub struct Rate {
    policy: RatePolicy,
    state: RateState,
    /// When the current wait was set: `until` is never later than this plus `max_wait`.
    set_at: Option<Host>,
    /// Secondary limits in a row, for the Backoff when the vendor names no wait.
    streak: u32,
    remaining: Option<u64>,
    live_limit: Option<u64>,
}

impl Rate {
    /// A new holder's machine: `Open`, knowing nothing, relearning from the first answer's headers. The
    /// budget is the installation's, so that answer says what another holder already spent.
    pub fn new(policy: RatePolicy) -> Rate {
        Rate { policy, state: RateState::Open, set_at: None, streak: 0, remaining: None, live_limit: None }
    }

    pub fn state(&self) -> RateState {
        self.state
    }

    /// The installation's live limit (`x-ratelimit-limit`) from the last answer that said it, never a
    /// constant: the watch kernel admits a subscription only under half of it (INIT §5).
    pub fn live_limit(&self) -> Option<u64> {
        self.live_limit
    }

    pub fn remaining(&self) -> Option<u64> {
        self.remaining
    }

    /// An answer arrived. `jitter` is the host's random draw for the Backoff (pass 0 for none).
    ///
    /// A wait already set is never shortened by an answer: answers from requests in flight before the limit
    /// can arrive after it, and only `tick` past `until` opens.
    pub fn answered(&mut self, now: Host, signal: &Signal, jitter: u32) {
        if signal.limit.is_some() {
            self.live_limit = signal.limit;
        }
        if signal.remaining.is_some() {
            self.remaining = signal.remaining;
        }
        let asked = if signal.secondary {
            let wait = match signal.retry_after {
                Some(wait) => wait,
                None => self.policy.backoff.next_delay(self.streak, jitter),
            };
            self.streak = self.streak.saturating_add(1);
            Some((wait, true))
        } else {
            self.streak = 0;
            if signal.remaining == Some(0) {
                // The primary budget is spent: wait for its reset, else as the vendor asks, else on Backoff.
                let wait =
                    signal.reset_in.or(signal.retry_after).unwrap_or_else(|| self.policy.backoff.next_delay(0, jitter));
                Some((wait, false))
            } else {
                signal.retry_after.map(|wait| (wait, false))
            }
        };
        let Some((wait, banned)) = asked else { return };
        let capped = wait > self.policy.max_wait;
        let until = now.plus(wait.min(self.policy.max_wait));
        let later = match self.state {
            RateState::Open => true,
            RateState::Throttled { until: held, .. } | RateState::Banned { until: held, .. } => until > held,
        };
        if later {
            self.state =
                if banned { RateState::Banned { until, capped } } else { RateState::Throttled { until, capped } };
            self.set_at = Some(now);
        }
        debug_assert!(self.check().is_ok(), "{:?}", self.check());
    }

    /// Time passed. At or past `until`, the machine opens.
    pub fn tick(&mut self, now: Host) {
        match self.state {
            RateState::Open => {}
            RateState::Throttled { until, .. } | RateState::Banned { until, .. } => {
                if now >= until {
                    self.state = RateState::Open;
                    self.set_at = None;
                }
            }
        }
        debug_assert!(self.check().is_ok(), "{:?}", self.check());
    }

    /// May a request go at `now`?
    pub fn may_send(&self, now: Host) -> Gate {
        match self.state {
            RateState::Open => Gate::Go,
            RateState::Throttled { until, .. } if now >= until => Gate::Go,
            RateState::Banned { until, .. } if now >= until => Gate::Go,
            RateState::Throttled { until, .. } => Gate::Wait { until, banned: false },
            RateState::Banned { until, .. } => Gate::Wait { until, banned: true },
        }
    }

    /// When this machine next needs a tick.
    pub fn deadline(&self) -> Option<Host> {
        match self.state {
            RateState::Open => None,
            RateState::Throttled { until, .. } | RateState::Banned { until, .. } => Some(until),
        }
    }

    /// The invariants (CONNECTOR.md §2), for the proofs.
    pub fn check(&self) -> Result<(), String> {
        match (self.state, self.set_at) {
            (RateState::Open, None) => Ok(()),
            (RateState::Open, Some(at)) => Err(format!("Open, yet a wait set at {at:?} is kept")),
            (RateState::Throttled { until, .. } | RateState::Banned { until, .. }, Some(at)) => {
                if until > at.plus(self.policy.max_wait) {
                    Err(format!("until {until:?} is past max_wait from {at:?}"))
                } else {
                    Ok(())
                }
            }
            (RateState::Throttled { .. } | RateState::Banned { .. }, None) => {
                Err("a wait with no instant it was set".into())
            }
        }
    }
}

#[cfg(test)]
#[path = "rate_tests.rs"]
mod tests;
