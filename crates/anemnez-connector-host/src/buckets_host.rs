//! The buckets' host (CONNECTOR.md §2, buckets per call; M m/92407 no-second-pacer): one [`Buckets`] per vendor account
//! (a bot, an installation), asked and debited in one hold, so two calls never both pass a bucket that admits one. The
//! kernel (`anemnez_connector::buckets`) decides; this keeps one per account and says each hold. One home for every
//! connector (rule 2): Slack's and Telegram's `send/pace.rs` were copies of it.
//!
//! What a call falls under stays the adapter's: its keys and paces ([`Under`]: Slack's channel and its methods' tiers,
//! Telegram's global, chat and group buckets), and its [`RatePolicy`] (how long a vendor's wait may hold an account).
//! This takes them as they're handed in and holds nothing of a vendor's own.
//!
//! - **Ask and debit, one hold** ([`Pacing::ask`]): every bucket the call falls under is asked, and on a go each is
//!   debited before the hold ends; a call that waits on one has taken nothing from the others.
//! - **A vendor's answer** ([`Pacing::answered`]): its [`Signal`] teaches the buckets the call fell under, a wait or a
//!   ban included, and a wait it asks is a hold, said.
//! - **Holds are said by event** ([`Pacing::holds`]): a count, watched, of every call held, by a bucket or by the vendor.
//! - **Nothing grows per key or per account** ([`Pacing::kept`], [`Pacing::accounts`]): each ask forgets every
//!   account's caught-up buckets, and an account with none left is forgotten whole, so a connector with many
//!   installations keeps only those with a wait still standing (M's should an-account-is-forgotten-too, m/94166).
//!
//! The lock is held for one ask-and-debit or one answer, never across an await: no call waits on the vendor under it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use anemnez_clock::Host;
use anemnez_connector::buckets::{Buckets, Under};
use anemnez_connector::rate::{Gate, RatePolicy, Signal};
use tokio::sync::watch;

#[cfg(test)]
#[path = "buckets_host_tests.rs"]
mod tests;

/// Every account's buckets, under one policy.
#[derive(Clone)]
pub struct Pacing {
    policy: RatePolicy,
    accounts: Arc<Mutex<HashMap<String, Buckets>>>, // lock: each account's buckets, held for one ask-and-debit or one answer, never across an await
    /// How many calls were held, by a bucket or by the vendor, since this host was made.
    holds: Arc<watch::Sender<u64>>,
}

impl Pacing {
    /// No account's buckets yet, each made under `policy` when its account is first asked.
    #[must_use]
    pub fn new(policy: RatePolicy) -> Pacing {
        Pacing { policy, accounts: Arc::default(), holds: Arc::new(watch::Sender::new(0)) }
    }

    /// May `account`'s call under `under` go at `now`? None: it may, and every bucket it falls under is debited as it
    /// goes. Some: not before then, nothing is debited, and the hold is said.
    ///
    /// # Errors
    /// The kernel's refusal (`pace-changed`: a key asked under another pace than its bucket's own), said whole: the
    /// call doesn't go.
    pub fn ask(&self, account: &str, under: &[Under], now: Host) -> Result<Option<Host>, String> {
        let mut accounts = self.accounts.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        forget_caught_up(&mut accounts, now);
        let buckets = accounts.entry(account.to_owned()).or_insert_with(|| Buckets::new(self.policy));
        match buckets.may_send(now, under)? {
            Gate::Go => {
                buckets.went(now, under);
                Ok(None)
            }
            Gate::Wait { until, .. } => {
                drop(accounts);
                self.holds.send_modify(|held| *held += 1);
                Ok(Some(until))
            }
        }
    }

    /// The vendor answered `account`'s call under `under` at `now`, saying `signal`: each bucket learns it, and a wait
    /// it asks (a `retry_after`, or a secondary limit, Telegram's flood wait) is a hold, said. `jitter` is the host's
    /// draw for the Backoff a secondary limit with no named wait grows by (pass 0 when the wait is named).
    pub fn answered(&self, account: &str, under: &[Under], now: Host, signal: &Signal, jitter: u32) {
        let mut accounts = self.accounts.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let buckets = accounts.entry(account.to_owned()).or_insert_with(|| Buckets::new(self.policy));
        buckets.answered(now, under, signal, jitter);
        drop(accounts);
        if signal.retry_after.is_some() || signal.secondary {
            self.holds.send_modify(|held| *held += 1);
        }
    }

    /// How many accounts are kept: those with a bucket not yet caught up at the last ask (an account the last ask found
    /// with none was forgotten whole).
    #[must_use]
    pub fn accounts(&self) -> usize {
        self.accounts.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len()
    }

    /// How many calls were held, watched: each hold, a bucket's or the vendor's, is said as it happens.
    #[must_use]
    pub fn holds(&self) -> watch::Receiver<u64> {
        self.holds.subscribe()
    }

    /// How many buckets `account` keeps at `now`, once its caught-up ones are forgotten (each [`Pacing::ask`] forgets
    /// them too, so an account's buckets don't grow per key ever asked).
    #[must_use]
    pub fn kept(&self, account: &str, now: Host) -> usize {
        let mut accounts = self.accounts.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        accounts.get_mut(account).map_or(0, |buckets| {
            buckets.tick(now);
            buckets.len()
        })
    }
}

/// Every account's caught-up buckets forgotten at `now`, and an account left with none forgotten whole: one pass, under
/// the ask's hold, over the accounts with a wait still standing (which is all this keeps).
fn forget_caught_up(accounts: &mut HashMap<String, Buckets>, now: Host) {
    accounts.retain(|_, buckets| {
        buckets.tick(now);
        !buckets.is_empty()
    });
}
