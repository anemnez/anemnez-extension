//! The per-issuer key-record cache (PRINCIPAL_TOKEN §4; D m/4, E m/5 direct): a pure, sync machine the
//! [`Verifier`](crate::principal::Verifier) hosts, so a token is one swarm read per issuer per [`KEY_AGE`], never one
//! per call. It saves the read, never a check: every token is still checked against the record (`key_for`).
//!
//! Per issuer, what is known and what is in flight:
//!
//! | Known | Means | A lookup |
//! |---|---|---|
//! | none, or stale | nothing usable | starts a flight ([`Step::Fetch`]), or joins the one in flight ([`Step::Join`]) |
//! | `Held { record, read_at }`, fresh | asked within [`KEY_AGE`] (its age runs from the ask) | uses it ([`Step::Use`]); a key id it lacks starts a flight at most once per [`REFETCH_EVERY`] |
//! | `Refused { why, read_at }`, fresh | `unknown-key` or `unattested` within [`REFUSED_AGE`] of its ask | is refused by the same name ([`Step::Refuse`]) |
//!
//! A read that ends Unclear backs the issuer off for [`UNANSWERED_FOR`]: its lookups are `lookup-unanswered` at once,
//! never a record and never a refusal, so a Fabric outage costs one wait per issuer per second, not one per call (B m/17496,
//! D m/17498). A backoff never shadows a fresh record and never makes an issuer look known: it has its own pool.
//!
//! A flight has an id and a deadline ([`FETCH_WITHIN`]). Past it every waiter is Unclear and the flight is gone; an
//! answer naming a flight that is gone or replaced is dropped ([`Settled::Dropped`]), so a late answer never
//! overwrites a newer record or revives a cleared one (E). An Unclear answer is never cached, and a stale record is
//! never used: past [`KEY_AGE`] with its refetch Unclear, the call is Unclear (D: a revoke that can't be read is not a
//! key that's still good). Every age is on [`Host`], so a laptop asleep through a revoke doesn't wake trusting the
//! old record (rule 3).
//!
//! Bounds (bounds.state): held records at most [`HELD_AT_MOST`] and refusals at most [`REFUSED_AT_MOST`], each its own
//! least-recently-used pool, so a flood of made-up issuers evicts only refusals, never a real issuer's record (D);
//! flights at most [`FLIGHTS_AT_MOST`], past which a lookup is Unclear at once.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use anemnez_clock::Host;
use anemnez_extension::flight::{self, Flights};
use anemnez_extension::principal::{KEYS_WITHIN_MS, KeyRecord, Lookup, Refusal};

/// How long a held record is used before it is read again: the worst-case latency of a revoke (PRINCIPAL_TOKEN §4).
pub const KEY_AGE: Duration = Duration::from_secs(60);
/// How long an issuer's `unknown-key` or `unattested` is answered from the cache.
pub const REFUSED_AGE: Duration = Duration::from_secs(5);
/// How often a token naming a key id the held record lacks (a rotation) may read the issuer again.
pub const REFETCH_EVERY: Duration = Duration::from_secs(1);
/// A flight's deadline: the Verifier's own bound on a key lookup.
pub const FETCH_WITHIN: Duration = Duration::from_millis(KEYS_WITHIN_MS);
/// Held records kept, least recently used evicted first.
pub const HELD_AT_MOST: usize = 1024;
/// Refusals kept, in a pool of their own.
pub const REFUSED_AT_MOST: usize = 256;
/// Flights at once; past it a lookup is Unclear at once, never queued.
pub const FLIGHTS_AT_MOST: usize = 64;
/// How long a read that ended Unclear holds the issuer's next read off: its lookups are Unclear at once meanwhile.
pub const UNANSWERED_FOR: Duration = Duration::from_secs(1);
/// Backoffs kept, in a pool of their own: evicting one only lets the next read happen sooner.
pub const UNANSWERED_AT_MOST: usize = 256;

/// A flight's id: [`KeyCache::fetched`] names it, so an answer for a flight that is gone is dropped. The flights are
/// the shared one-flight kernel's (SHARED.md row 72), never a copy.
pub use anemnez_extension::flight::FlightId as Flight;

/// What a lookup is to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Check the token against this record.
    Use(KeyRecord),
    /// Refuse it by this name.
    Refuse(Refusal),
    /// Read the issuer's record, as this flight, and hand the answer to [`KeyCache::fetched`].
    Fetch(Flight),
    /// Wait for this flight's answer, bounded by its deadline.
    Join(Flight),
}

/// What a flight's answer did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Settled {
    /// The flight's waiters take this answer.
    Answered(Result<KeyRecord, Refusal>),
    /// The flight was gone (past its deadline, cleared or replaced): the answer is dropped.
    Dropped,
}

#[derive(Clone, Debug)]
enum Known {
    Held { record: KeyRecord, read_at: Host },
    Refused { why: Refusal, read_at: Host },
}

#[derive(Debug, Default)]
struct Entry {
    known: Option<Known>,
    /// When this issuer was last read, for the key-id bypass.
    last_read: Option<Host>,
    /// Until when its next read is held off, after a read that ended Unclear.
    backoff: Option<Host>,
    /// Its place in the backoff pool's order.
    backed: u64,
    /// Its place in its pool's order.
    used: u64,
}

/// The cache: see the module's docs.
#[derive(Debug)]
pub struct KeyCache {
    entries: HashMap<String, Entry>,
    /// Each pool's order, least recently used first: `used` to issuer.
    held: BTreeMap<u64, String>,
    refused: BTreeMap<u64, String>,
    unanswered: BTreeMap<u64, String>,
    /// The flights in the air, by issuer; each asked-at is when its answer's age runs from, so a slow answer never
    /// stretches KEY_AGE (B m/17752).
    flights: Flights<String, Host>,
    tick: u64,
}

impl Default for KeyCache {
    fn default() -> KeyCache {
        KeyCache::new()
    }
}

impl KeyCache {
    #[must_use]
    pub fn new() -> KeyCache {
        KeyCache {
            entries: HashMap::new(),
            held: BTreeMap::new(),
            refused: BTreeMap::new(),
            unanswered: BTreeMap::new(),
            flights: Flights::new(FLIGHTS_AT_MOST),
            tick: 0,
        }
    }

    /// What a token from `issuer` naming `key_id` is to do, at `now`.
    pub fn lookup(&mut self, issuer: &str, key_id: &str, now: Host) -> Step {
        self.expire(now);
        let in_flight = self.flights.live(&issuer.to_owned()).map(|(flight, _)| flight);
        let entry = self.entries.entry(issuer.to_owned()).or_default();
        let fresh = match &entry.known {
            Some(Known::Held { record, read_at }) if now < *read_at + KEY_AGE => Some(Ok(record.clone())),
            Some(Known::Refused { why, read_at }) if now < *read_at + REFUSED_AGE => Some(Err(why.clone())),
            _ => None,
        };
        let step = match (fresh, in_flight) {
            (Some(Ok(record)), flight) => {
                let has = record.keys.iter().any(|k| k.key_id == key_id);
                let may_refetch = entry.last_read.is_none_or(|last| now >= last + REFETCH_EVERY);
                match flight {
                    _ if has => Step::Use(record),
                    Some(f) => Step::Join(f),
                    None if may_refetch => return self.start(issuer, now),
                    // A key id the record lacks, read again too lately: the check refuses it by the record.
                    None => Step::Use(record),
                }
            }
            (Some(Err(why)), _) => Step::Refuse(why),
            (None, Some(f)) => Step::Join(f),
            // Backed off after an Unclear read: Unclear at once, never a stale record (D m/17498).
            (None, None) if entry.backoff.is_some_and(|until| now < until) => {
                return Step::Refuse(Refusal::LookupUnanswered(Lookup::Keys));
            }
            (None, None) => {
                // A backoff past its time is dropped where it is met, so `backed_off` counts only live ones (B).
                self.unback(issuer);
                return self.start(issuer, now);
            }
        };
        self.touch(issuer);
        step
    }

    /// The answer to `flight`'s read of `issuer`, at `now`.
    pub fn fetched(&mut self, issuer: &str, flight: Flight, answer: Result<KeyRecord, Refusal>, now: Host) -> Settled {
        self.expire(now);
        if !self.entries.contains_key(issuer) {
            return Settled::Dropped;
        }
        let Some(asked) = self.flights.settle(&issuer.to_owned(), flight) else { return Settled::Dropped };
        match &answer {
            Ok(record) => {
                self.unback(issuer);
                self.know(issuer, Known::Held { record: record.clone(), read_at: asked });
            }
            Err(why @ (Refusal::UnknownKey | Refusal::Unattested)) => {
                self.unback(issuer);
                self.know(issuer, Known::Refused { why: why.clone(), read_at: asked });
            }
            // Unclear is never a record: what was known stays as it was, a stale record stays unused, and the next
            // read is held off for UNANSWERED_FOR.
            Err(_) => self.back_off(issuer, now),
        }
        Settled::Answered(answer)
    }

    /// Clear every flight past its deadline at `now`: each one's waiters are Unclear. Answers for them are dropped.
    pub fn expire(&mut self, now: Host) -> Vec<(String, Flight)> {
        let gone = self.flights.expire(now);
        for (issuer, _) in &gone {
            // A flight past its deadline is an Unclear read.
            self.back_off(issuer, now);
        }
        gone
    }

    /// The next flight deadline, for the host's timer.
    #[must_use]
    pub fn next_deadline(&self) -> Option<Host> {
        self.flights.next_deadline()
    }

    /// How many records are held, refusals kept, and flights in the air.
    #[must_use]
    pub fn counts(&self) -> (usize, usize, usize) {
        (self.held.len(), self.refused.len(), self.flights.len())
    }

    /// How many issuers are backed off: a lapsed backoff counts until a lookup meets it or it is evicted.
    #[must_use]
    pub fn backed_off(&self) -> usize {
        self.unanswered.len()
    }

    /// Hold `issuer`'s next read off until `now + UNANSWERED_FOR`, in the backoff pool, evicting its oldest past the cap.
    /// A backoff past its time is dropped by the next lookup that meets it, or by eviction: no sweep is needed, since the
    /// pool is capped and a lapsed backoff only lets a read happen (E m/17516).
    fn back_off(&mut self, issuer: &str, now: Host) {
        self.unback(issuer);
        self.tick += 1;
        let tick = self.tick;
        let entry = self.entries.entry(issuer.to_owned()).or_default();
        entry.backoff = Some(now + UNANSWERED_FOR);
        entry.backed = tick;
        self.unanswered.insert(tick, issuer.to_owned());
        while self.unanswered.len() > UNANSWERED_AT_MOST {
            let Some((_, evicted)) = self.unanswered.pop_first() else { break };
            if let Some(entry) = self.entries.get_mut(&evicted) {
                entry.backoff = None;
            }
            self.forget_if_bare(&evicted);
        }
    }

    fn unback(&mut self, issuer: &str) {
        if let Some(entry) = self.entries.get_mut(issuer)
            && entry.backoff.take().is_some()
        {
            self.unanswered.remove(&entry.backed);
        }
    }

    fn start(&mut self, issuer: &str, now: Host) -> Step {
        let flight = match self.flights.lookup(&issuer.to_owned(), now, now + FETCH_WITHIN) {
            flight::Step::Fly(flight) => flight,
            // A join can't come here: a lookup meets the live flight first. Full is Unclear at once, never queued.
            // A step this build doesn't know (Step is non_exhaustive) is Unclear too, never guessed.
            flight::Step::Join { .. } | flight::Step::Full | _ => {
                self.forget_if_bare(issuer);
                return Step::Refuse(Refusal::LookupUnanswered(Lookup::Keys));
            }
        };
        let entry = self.entries.entry(issuer.to_owned()).or_default();
        entry.last_read = Some(now);
        Step::Fetch(flight)
    }

    /// Put what `issuer` is known as in its pool, evicting that pool's least recently used past its cap.
    fn know(&mut self, issuer: &str, known: Known) {
        self.unpool(issuer);
        let held = matches!(known, Known::Held { .. });
        if let Some(entry) = self.entries.get_mut(issuer) {
            entry.known = Some(known);
        }
        self.tick += 1;
        let tick = self.tick;
        if let Some(entry) = self.entries.get_mut(issuer) {
            entry.used = tick;
        }
        let (pool, cap) = if held { (&mut self.held, HELD_AT_MOST) } else { (&mut self.refused, REFUSED_AT_MOST) };
        pool.insert(tick, issuer.to_owned());
        let mut evicted = Vec::new();
        while pool.len() > cap {
            let Some((_, gone)) = pool.pop_first() else { break };
            evicted.push(gone);
        }
        for gone in evicted {
            if let Some(entry) = self.entries.get_mut(&gone) {
                entry.known = None;
            }
            self.forget_if_bare(&gone);
        }
    }

    fn touch(&mut self, issuer: &str) {
        let Some(entry) = self.entries.get(issuer) else { return };
        let Some(known) = &entry.known else { return };
        let held = matches!(known, Known::Held { .. });
        let old = entry.used;
        self.tick += 1;
        let tick = self.tick;
        let pool = if held { &mut self.held } else { &mut self.refused };
        if pool.remove(&old).is_some() {
            pool.insert(tick, issuer.to_owned());
            if let Some(entry) = self.entries.get_mut(issuer) {
                entry.used = tick;
            }
        }
    }

    fn unpool(&mut self, issuer: &str) {
        if let Some(entry) = self.entries.get(issuer) {
            self.held.remove(&entry.used);
            self.refused.remove(&entry.used);
        }
    }

    /// An entry with nothing known and nothing in flight goes, so lookups alone never grow the map.
    fn forget_if_bare(&mut self, issuer: &str) {
        let flying = self.flights.live(&issuer.to_owned()).is_some();
        if !flying && self.entries.get(issuer).is_some_and(|e| e.known.is_none() && e.backoff.is_none()) {
            self.entries.remove(issuer);
        }
    }
}

#[cfg(test)]
#[path = "key_cache_tests.rs"]
mod tests;
