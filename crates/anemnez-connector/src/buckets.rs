//! buckets: may a call go now, asked of every bucket it falls under (CONNECTOR.md §2, buckets per call; D m/78158
//! ruling 2, M's [debit-when-it-goes] m/78355).
//!
//! The adapter names the buckets a call falls under (a method tier, a channel, a chat, the account's global bucket);
//! this decides. Each bucket keeps two things, both pure over the instants handed in:
//!
//! - **What the vendor said**: one [`Rate`] per bucket, learning from every answer's [`Signal`] as it does alone.
//! - **What the vendor publishes but never says per answer**, its [`Pace`]: Slack's one post a second per channel,
//!   Telegram's thirty a second per bot and one a second per chat. A pace is a GCRA, one instant per bucket (the
//!   theoretical arrival time `tat`): a call may go while `now + (burst - 1) * per >= tat`, and going moves `tat` to
//!   `max(tat, now) + per`. So `burst` calls may go at once after a quiet spell, then one each `per`.
//!
//! **Asking is a read.** [`Buckets::may_send`] changes nothing, and answers the latest of every bucket's wait, so a quiet
//! bucket never lets a call past a spent one. **Going debits** every bucket the call falls under together, and only
//! when it goes ([`Buckets::went`]): a call still waiting on one has taken nothing from the others. An answer is handed
//! to every bucket the call fell under ([`Buckets::answered`]): each learns its wait or ban, and only a bucket the
//! vendor's budget counts (`told`) learns the budget, so a per-channel bucket never holds the account's count. One key
//! has one pace: asking under another than a pacing bucket's own is refused before the call, never mixed.
//!
//! A bucket that is open, with its pace caught up, holds nothing a fresh one wouldn't: [`Buckets::tick`] forgets it, so a
//! bucket per channel doesn't grow without bound.

use std::collections::BTreeMap;
use std::time::Duration;

use anemnez_clock::Host;

use crate::rate::{Gate, Rate, RatePolicy, RateState, Signal};

/// A key named under another pace than its bucket's own.
pub const PACE_CHANGED: &str = "pace-changed";

#[cfg(test)]
#[path = "buckets_tests.rs"]
mod tests;

/// A vendor's published budget for one bucket: `burst` calls at once, then one each `per`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pace {
    pub per: Duration,
    pub burst: u32,
}

impl Pace {
    /// One call each `per`, none at once past it.
    #[must_use]
    pub fn every(per: Duration) -> Pace {
        Pace { per, burst: 1 }
    }

    /// How far ahead of now a bucket's `tat` may stand and a call still go: `(burst - 1) * per`.
    fn slack(self) -> Duration {
        self.per.saturating_mul(self.burst.saturating_sub(1))
    }
}

/// One bucket a call falls under: its key, its pace when the vendor publishes one, and whether an answer's budget
/// (its limit, remaining and reset) counts it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Under {
    pub key: String,
    pub pace: Option<Pace>,
    /// The vendor's budget headers count this bucket (E m/82468): an answer's `limit`, `remaining` and `reset_in`
    /// teach only such a bucket, never a per-channel one beside it. Every bucket learns a `retry_after` and a ban.
    pub told: bool,
}

impl Under {
    /// The bucket `key`, paced by `pace`: an answer's budget isn't its.
    #[must_use]
    pub fn paced(key: impl Into<String>, pace: Pace) -> Under {
        Under { key: key.into(), pace: Some(pace), told: false }
    }

    /// The bucket `key`, held by what the vendor says, its budget headers included.
    #[must_use]
    pub fn said(key: impl Into<String>) -> Under {
        Under { key: key.into(), pace: None, told: true }
    }
}

/// One bucket's state.
#[derive(Clone, Debug)]
struct Bucket {
    rate: Rate,
    /// The pace's theoretical arrival time: when the next call would be due at an even pace. None: never debited, or
    /// caught up and forgotten.
    tat: Option<Host>,
    /// The pace it was last debited under, for the invariant.
    pace: Option<Pace>,
}

/// Every bucket of one vendor account, by key.
#[derive(Clone, Debug)]
pub struct Buckets {
    policy: RatePolicy,
    buckets: BTreeMap<String, Bucket>,
}

impl Buckets {
    /// A new holder's buckets: none yet, each made open the first time a call falls under it (a new holder relearns,
    /// as [`Rate::new`] does).
    #[must_use]
    pub fn new(policy: RatePolicy) -> Buckets {
        Buckets { policy, buckets: BTreeMap::new() }
    }

    /// May a call falling under `under` go at `now`? The latest wait of every bucket, vendor's or pace's: a read.
    ///
    /// # Errors
    /// `pace-changed`: a bucket still pacing is named under another pace than its own (one key, one pace). Refused
    /// here, before the call goes, never after it (J m/82700), so the buckets never undercount a call the vendor saw.
    pub fn may_send(&self, now: Host, under: &[Under]) -> Result<Gate, String> {
        self.one_pace(under)?;
        let mut gate = Gate::Go;
        for u in under {
            let Some(bucket) = self.buckets.get(&u.key) else { continue };
            gate = later(gate, bucket.rate.may_send(now));
            if let (Some(pace), Some(tat)) = (u.pace, bucket.tat)
                && now.plus(pace.slack()) < tat
            {
                let until = now.plus(tat.saturating_since(now).saturating_sub(pace.slack()));
                gate = later(gate, Gate::Wait { until, banned: false });
            }
        }
        Ok(gate)
    }

    /// Whether every pacing bucket of `under` is named under its own pace.
    fn one_pace(&self, under: &[Under]) -> Result<(), String> {
        for u in under {
            if let (Some(pace), Some(bucket)) = (u.pace, self.buckets.get(&u.key))
                && bucket.tat.is_some()
                && bucket.pace.is_some_and(|own| own != pace)
            {
                return Err(format!(
                    "{PACE_CHANGED}: bucket {} paces at {:?}, named at {pace:?}: one key, one pace",
                    u.key, bucket.pace
                ));
            }
        }
        Ok(())
    }

    /// A call falling under `under` went at `now`: every bucket's pace is debited together, always, since the vendor
    /// saw it (J m/82700). A pacing bucket keeps its own pace; [`Buckets::may_send`] refused another before the call.
    pub fn went(&mut self, now: Host, under: &[Under]) {
        for u in under {
            let bucket = self.bucket(&u.key);
            if let Some(named) = u.pace {
                let pace = match (bucket.tat, bucket.pace) {
                    (Some(_), Some(own)) => own,
                    _ => named,
                };
                let from = bucket.tat.map_or(now, |tat| tat.max(now));
                bucket.tat = Some(from.plus(pace.per));
                bucket.pace = Some(pace);
            }
        }
        debug_assert!(self.check(now).is_ok(), "{:?}", self.check(now));
    }

    /// An answer to a call falling under `under` arrived at `now`: each of its buckets learns from it.
    pub fn answered(&mut self, now: Host, under: &[Under], signal: &Signal, jitter: u32) {
        // A budget the vendor counts is the told buckets'; a wait or a ban holds every bucket the call fell under.
        let untold = Signal { limit: None, remaining: None, reset_in: None, ..*signal };
        for u in under {
            let said = if u.told { signal } else { &untold };
            self.bucket(&u.key).rate.answered(now, said, jitter);
        }
    }

    /// Time passed: each bucket's wait opens at its end, and a bucket that holds nothing a fresh one wouldn't is
    /// forgotten.
    pub fn tick(&mut self, now: Host) {
        self.buckets.retain(|_, bucket| {
            bucket.rate.tick(now);
            if bucket.tat.is_some_and(|tat| tat <= now) {
                bucket.tat = None;
            }
            !(bucket.rate.state() == RateState::Open && bucket.tat.is_none() && bucket.rate.remaining().is_none())
        });
    }

    /// When the buckets next need a tick: the earliest vendor wait's end or pace catching up.
    #[must_use]
    pub fn deadline(&self) -> Option<Host> {
        self.buckets.values().flat_map(|bucket| [bucket.rate.deadline(), bucket.tat]).flatten().min()
    }

    /// How many buckets are kept.
    #[must_use]
    pub fn len(&self) -> usize {
        self.buckets.len()
    }

    /// Whether none is.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.buckets.is_empty()
    }

    /// The invariants (CONNECTOR.md §2), at `now`: each bucket's rate keeps its own, and no pace stands further ahead
    /// of now than its burst allows (a call went only when its pace let it).
    ///
    /// # Errors
    /// The first broken, by bucket.
    pub fn check(&self, now: Host) -> Result<(), String> {
        for (key, bucket) in &self.buckets {
            bucket.rate.check().map_err(|why| format!("{key}: {why}"))?;
            if let (Some(tat), Some(pace)) = (bucket.tat, bucket.pace)
                && tat > now.plus(pace.slack() + pace.per)
            {
                return Err(format!("{key}: its pace stands at {tat:?}, past {now:?} by more than its burst"));
            }
        }
        Ok(())
    }

    fn bucket(&mut self, key: &str) -> &mut Bucket {
        let policy = self.policy;
        self.buckets.entry(key.to_owned()).or_insert_with(|| Bucket { rate: Rate::new(policy), tat: None, pace: None })
    }
}

/// The later of two gates: a wait over a go, the later wait over the earlier, and banned when either is at that
/// instant.
fn later(a: Gate, b: Gate) -> Gate {
    match (a, b) {
        (Gate::Go, other) | (other, Gate::Go) => other,
        (Gate::Wait { until: x, banned: bx }, Gate::Wait { until: y, banned: by }) => match x.cmp(&y) {
            std::cmp::Ordering::Less => Gate::Wait { until: y, banned: by },
            std::cmp::Ordering::Greater => Gate::Wait { until: x, banned: bx },
            std::cmp::Ordering::Equal => Gate::Wait { until: x, banned: bx || by },
        },
    }
}
