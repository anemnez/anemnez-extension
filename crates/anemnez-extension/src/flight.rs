//! One flight per key (SHARED.md row 72, M m/22 direct): a pure kernel, generic over the instant its host hands in
//! (`Mono` or `Host`), so a read or a write asked for by many callers at once goes out once.
//!
//! - A lookup either starts a flight ([`Step::Fly`]), with an id and a deadline, or joins the one in the air
//!   ([`Step::Join`]), told its id and its deadline. Past [`Flights::new`]'s cap it is [`Step::Full`], never queued.
//! - **A caller that must not take an older answer** ([`Flights::lookup_from`]; fabricd's watch-joins-after-wake, D
//!   m/64058, M m/98098) joins only a flight asked at or after its `from`; else a new flight takes the old one's place,
//!   and the old one's answer is dropped as a gone flight's is. The host still tells the old one's waiters by its id.
//! - **Every bound is the waiter's own**: a joiner waits on its host to the earlier of its own deadline and the
//!   flight's. A flight's waiters are answered only through [`Flights::settle`].
//! - **A flight nobody drives ends at its deadline** ([`Flights::expire`]): a cancelled caller frees its key by its
//!   bound, with no guard to remember. A joiner that finds its flight gone looks up again, inside its own bound.
//! - **An answer naming a flight that is gone or replaced is dropped**: [`Flights::settle`] answers `None`, so a late
//!   answer never overwrites a newer one.
//! - [`Flights::next_deadline`] is the host's one timer.
//!
//! The answer itself travels on the host, which holds each flight's channel by its id: the kernel judges only
//! whether an answer is taken.

use std::collections::HashMap;
use std::hash::Hash;

/// A flight's id: an answer names it, so one for a flight that is gone is dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FlightId(u64);

/// What a lookup is to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Step<I> {
    /// Ask, as this flight, and settle it with the answer.
    Fly(FlightId),
    /// Wait for this flight's answer, to the earlier of the waiter's own deadline and `by`.
    Join { flight: FlightId, by: I },
    /// As many flights as the cap are in the air: answer the caller at once, never queue it.
    Full,
}

#[derive(Clone, Copy, Debug)]
struct Live<I> {
    flight: FlightId,
    asked: I,
    by: I,
}

/// The flights in the air, by key.
#[derive(Clone, Debug)]
pub struct Flights<K, I> {
    live: HashMap<K, Live<I>>,
    next: u64,
    at_most: usize,
}

impl<K: Eq + Hash + Clone, I: Ord + Copy> Flights<K, I> {
    /// At most `at_most` flights at once.
    #[must_use]
    pub fn new(at_most: usize) -> Flights<K, I> {
        Flights { live: HashMap::new(), next: 0, at_most }
    }

    /// Start a flight for `key`, asked at `now` and ending at `by`, or join the live one. A flight past its deadline
    /// is gone, and a new one starts.
    pub fn lookup(&mut self, key: &K, now: I, by: I) -> Step<I> {
        self.look(key, now, by, None)
    }

    /// As [`Flights::lookup`], for a caller that takes no answer asked before `from` (a round a change woke, say):
    /// it joins the live flight only when that was asked at or after `from`. Otherwise a new flight takes its place,
    /// and the replaced one's [`Flights::settle`] answers `None`, as a gone flight's does. Its waiters are the host's
    /// to tell by its id, since the answer travels there.
    pub fn lookup_from(&mut self, key: &K, now: I, by: I, from: I) -> Step<I> {
        self.look(key, now, by, Some(from))
    }

    fn look(&mut self, key: &K, now: I, by: I, from: Option<I>) -> Step<I> {
        match self.live.get(key) {
            Some(live) if now < live.by && from.is_none_or(|from| live.asked >= from) => {
                Step::Join { flight: live.flight, by: live.by }
            }
            Some(_) => {
                self.live.remove(key);
                self.fly(key, now, by)
            }
            None => self.fly(key, now, by),
        }
    }

    /// The live flight for `key`, if any, and its deadline.
    #[must_use]
    pub fn live(&self, key: &K) -> Option<(FlightId, I)> {
        self.live.get(key).map(|l| (l.flight, l.by))
    }

    /// `flight` answered for `key`: `Some(asked)` when it is the live flight, so its waiters take the answer and it
    /// ends; `None` when it is gone or replaced, so the answer is dropped.
    pub fn settle(&mut self, key: &K, flight: FlightId) -> Option<I> {
        let live = self.live.get(key).filter(|l| l.flight == flight)?;
        let asked = live.asked;
        self.live.remove(key);
        Some(asked)
    }

    /// End every flight past its deadline at `now`, in a stated order (by deadline, then id), so a host that acts on
    /// each replays the same for the same inputs (E's nit, m/72769); each one's waiters answer by their own rule.
    pub fn expire(&mut self, now: I) -> Vec<(K, FlightId)> {
        let mut gone: Vec<(I, FlightId, K)> =
            self.live.iter().filter(|(_, l)| now >= l.by).map(|(k, l)| (l.by, l.flight, k.clone())).collect();
        gone.sort_by_key(|(by, flight, _)| (*by, *flight));
        for (_, _, key) in &gone {
            self.live.remove(key);
        }
        gone.into_iter().map(|(_, flight, key)| (key, flight)).collect()
    }

    /// The earliest flight deadline: the host's one timer.
    #[must_use]
    pub fn next_deadline(&self) -> Option<I> {
        self.live.values().map(|l| l.by).min()
    }

    /// When the oldest flight in the air was asked: what a host says of its flights (their count is [`Flights::len`]).
    #[must_use]
    pub fn oldest_asked(&self) -> Option<I> {
        self.live.values().map(|l| l.asked).min()
    }

    /// Flights in the air.
    #[must_use]
    pub fn len(&self) -> usize {
        self.live.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.live.is_empty()
    }

    fn fly(&mut self, key: &K, now: I, by: I) -> Step<I> {
        if self.live.len() >= self.at_most {
            return Step::Full;
        }
        self.next += 1;
        let flight = FlightId(self.next);
        self.live.insert(key.clone(), Live { flight, asked: now, by });
        Step::Fly(flight)
    }
}

#[cfg(test)]
#[path = "flight_tests.rs"]
mod tests;
