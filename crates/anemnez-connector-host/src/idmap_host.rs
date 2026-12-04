//! The id map's host (CONNECTOR.md §6b, v0.7; D m/72686, M m/72684): the fold kept current, and a mint that never
//! gives a key two ids.
//!
//! - **Every append is conditional, and the chain judges it.** `Mapped` goes at the tail seq this host's fold is
//!   current to, under the Holder's fence. A tail that moved is `Moved`: read to the tail, apply, and settle by value
//!   ([`IdMap::settle`]): `Theirs` adopts, `Absent` appends again, the same id, at the new tail. A newer fence on the
//!   chain is `Fenced`: this holder is deposed, answers `NotYet`, and mints no more.
//! - **The fold is the second wall:** the first `Mapped` for a key on the chain is its id; a later one is folded away
//!   and counted ([`IdMap::duplicates`]).
//! - **Nested bounds** (rule 4): each append and read gets [`inner`] of what remains of the mint's bound, so the
//!   host's answer comes first. A second caller for a key in flight waits on the first only to its **own** bound.
//! - **One mint per key** is the shared one-flight kernel's (SHARED.md row 72): a cancelled mint's flight ends at its
//!   deadline, so no guard frees it.
//! - The pure decision is `settle`'s; this only loops, on Backoff, inside the bound.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anemnez_clock::{Backoff, Clock, Mono};
use anemnez_connector::idmap::{IdMap, Record, Settled};
use anemnez_extension::flight::{FlightId, Flights, Step};
use tokio::sync::watch;

use crate::host::Draws;
use crate::stream_host::{Answer, inner};

/// The chain's answer to one conditional append. Non-exhaustive, so a variant added later breaks no matcher.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Appended {
    /// Appended as record `seq`, one past the tail it was conditional on.
    Recorded { seq: u64 },
    /// The tail wasn't `at`: another record landed first.
    Moved { tail: u64 },
    /// A record with a newer fence is on the chain: this holder is deposed.
    Fenced,
    /// Refused for another reason, by name.
    Refused { why: String },
    /// No plain answer: a timeout, a lost connection. It may have landed.
    Unclear,
}

/// The chain's answer to a read of the records after a seq. Non-exhaustive (M's [since-gains-a-variant-breaking]).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Since {
    /// The id-map records in `(from, through]`, each with its seq: every one in that span, none skipped. `through` is
    /// the last seq the read covered, of any kind (a page may end short of the tail), and `tail` the chain's tail.
    Read { records: Vec<(u64, Record)>, through: u64, tail: u64 },
    /// No plain answer: a timeout, a read the disk failed. Asked again.
    Unclear,
    /// A record past `from` reads but isn't an id-map record: a broken chain, said by name and never retried (M's
    /// [since-says-a-broken-record]). The why names no record's bytes.
    Refused { why: String },
}

/// The registry's chain, as the id map's host sees it: Registry's id-map face (§4's host), typed, since the map reads
/// records rather than a tail by record id. Records number from 1; the tail is the last record's seq, 0 when empty.
pub trait MapChain: Send + Sync + 'static {
    /// Append `record` only if the tail is still `at` and no newer fence than `fence` is on the chain. A refusal's
    /// `why` never carries a record's bytes: a `Mapped` holds a person's ticket key, and the why reaches a caller's
    /// error (M's nit, m/72705).
    fn append<'a>(&'a self, record: &'a Record, at: u64, fence: u64, bound: Duration) -> Answer<'a, Appended>;
    /// The id-map records after seq `from`, a page at a time.
    fn since(&self, from: u64, bound: Duration) -> Answer<'_, Since>;
}

/// A mint's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Minted {
    /// The key's id: the chain's first `Mapped` for it.
    Id(String),
    /// No id within the bound, or this holder is deposed; said by name. A write that would name the id waits.
    NotYet { why: String },
}

/// What an id resolves to.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Resolved {
    /// The vendor host and key the chain mapped it to.
    Key { host: String, key: String },
    /// The chain, read to its tail, maps no key to it: an id this server never minted.
    Unknown,
    /// Not read to the tail within the bound, or the chain is broken; said by name. Never read as unknown.
    NotYet { why: String },
}

/// How the host mints.
#[derive(Clone)]
pub struct MintPolicy {
    /// The id's prefix, with its colon: `tracker:` or `forge:`.
    pub prefix: String,
    /// The Holder's term, carried by every append.
    pub fence: u64,
    /// The wait after a read that didn't answer.
    pub backoff: Backoff,
}

/// 128 random bits for a new id: the product's injected source, so a proof draws what it chooses.
pub type Draw = Arc<dyn Fn() -> [u8; 16] + Send + Sync>;

/// The id map's host: one per binding's chain, under the binding's Holder.
#[derive(Clone)]
pub struct IdMaps {
    inner: Arc<Inner>,
}

struct Inner {
    chain: Arc<dyn MapChain>,
    clock: Clock,
    policy: MintPolicy,
    draw: Draw,
    state: Mutex<State>,
}

struct State {
    map: IdMap,
    /// The seq the fold is current to.
    tail: u64,
    deposed: bool,
    /// One mint per key: the shared one-flight kernel (SHARED.md row 72), and each flight's answer channel by its id.
    flights: Flights<(String, String), Mono>,
    answers: HashMap<FlightId, watch::Sender<Option<Minted>>>,
    draws: Draws,
}

/// Mints in flight at once; past it a mint answers `NotYet` at once, never queued.
pub const MINTS_AT_MOST: usize = 64;

impl IdMaps {
    /// The host resumed from the chain's id-map records read so far, each with its seq, and the tail they were read
    /// to.
    #[must_use]
    pub fn new(
        chain: Arc<dyn MapChain>,
        clock: Clock,
        policy: MintPolicy,
        draw: Draw,
        records: &[(u64, Record)],
        tail: u64,
    ) -> IdMaps {
        let map = IdMap::fold(records.iter().map(|(_, r)| r));
        let state = State {
            map,
            tail,
            deposed: false,
            flights: Flights::new(MINTS_AT_MOST),
            answers: HashMap::new(),
            draws: Draws::default(),
        };
        IdMaps { inner: Arc::new(Inner { chain, clock, policy, draw, state: Mutex::new(state) }) }
    }

    /// Apply a read the caller made of the chain: every id-map record in `(from, through]`, as [`Since::Read`]. It
    /// applies only when `from` is no later than the fold's tail, so the fold never skips a record (M's must
    /// [the-fold-never-skips], m/72705); a read from past it is a gap, refused, and read by the next mint. Returns
    /// whether it applied.
    pub fn apply(&self, from: u64, records: &[(u64, Record)], through: u64) -> bool {
        take(&mut self.state(), from, records, through)
    }

    /// The key's id, if the fold holds one.
    #[must_use]
    pub fn id_of(&self, host: &str, key: &str) -> Option<String> {
        self.state().map.id_of(host, key).map(str::to_owned)
    }

    /// What `id` names, within `bound`: from the fold, else read from the chain to its tail first, so an id another
    /// host minted since this fold last read is found, and [`Resolved::Unknown`] is said only once the read is whole
    /// (rule 5: absent by value, never by a stale fold).
    pub async fn resolve(&self, id: &str, bound: Duration) -> Resolved {
        let deadline = self.inner.clock.now_mono() + bound;
        let mut misses = 0u32;
        loop {
            if let Some((host, key)) = self.state().map.key_of(id) {
                return Resolved::Key { host: host.to_owned(), key: key.to_owned() };
            }
            let Some(left) = self.left(deadline) else {
                return Resolved::NotYet { why: "the bound passed reading the chain".to_owned() };
            };
            match self.read(left).await {
                Ok(Some(true)) => {
                    let state = self.state();
                    return state.map.key_of(id).map_or(Resolved::Unknown, |(host, key)| Resolved::Key {
                        host: host.to_owned(),
                        key: key.to_owned(),
                    });
                }
                Ok(Some(false)) => continue,
                Ok(None) => {}
                Err(why) => return Resolved::NotYet { why: format!("the chain is broken: {why}") },
            }
            let jitter = self.state().draws.next();
            let wait = self.inner.policy.backoff.next_delay(misses, jitter).min(left);
            misses = misses.saturating_add(1);
            self.inner.clock.sleep(wait).await;
        }
    }

    /// The seq the fold is current to, and how many duplicates it has folded away.
    #[must_use]
    pub fn tail(&self) -> (u64, u64) {
        let state = self.state();
        (state.tail, state.map.duplicates())
    }

    /// The key's id, minted if it has none, within `bound`. One flight per key (SHARED.md row 72): a second caller
    /// joins it, to the earlier of its own bound and the flight's; a flight whose caller was cancelled ends at its
    /// deadline, and a joiner then looks up again inside its own bound.
    pub async fn mint(&self, host: &str, key: &str, binding: &str, bound: Duration) -> Minted {
        let deadline = self.inner.clock.now_mono() + bound;
        let at = (host.to_owned(), key.to_owned());
        loop {
            let now = self.inner.clock.now_mono();
            let step = {
                let mut state = self.state();
                if let Some(id) = state.map.id_of(host, key) {
                    return Minted::Id(id.to_owned());
                }
                if state.deposed {
                    return deposed();
                }
                for (_, gone) in state.flights.expire(now) {
                    state.answers.remove(&gone);
                }
                match state.flights.lookup(&at, now, deadline) {
                    Step::Fly(flight) => {
                        state.answers.insert(flight, watch::channel(None).0);
                        Ok(flight)
                    }
                    Step::Join { flight, by } => Err((state.answers.get(&flight).map(watch::Sender::subscribe), by)),
                    Step::Full => return not_yet("too many mints in flight"),
                    // A step this build doesn't know (Step is non_exhaustive): never guessed, answered as not yet.
                    _ => return not_yet("an unknown flight step"),
                }
            };
            match step {
                Ok(flight) => {
                    // A cancel frees the key at once; the flight's deadline is the backstop (D's should
                    // [a-cancel-releases-at-once], m/72767). A settle after the answer is a no-op by id.
                    let _release = Release { maps: self, at: &at, flight };
                    let answer = self.run(host, key, binding, deadline).await;
                    let mut state = self.state();
                    let taken = state.flights.settle(&at, flight).is_some();
                    if let Some(tx) = state.answers.remove(&flight)
                        && taken
                    {
                        tx.send_replace(Some(answer.clone()));
                    }
                    return answer;
                }
                Err((None, _)) => return not_yet("a flight in the air had no answer channel"),
                Err((Some(mut theirs), by)) => {
                    let waited = self.inner.clock.timeout_at(deadline.min(by), theirs.wait_for(Option::is_some)).await;
                    match waited {
                        Ok(Ok(answer)) => return answer.clone().unwrap_or_else(|| not_yet("no answer")),
                        // The flight ended without an answer, or reached its deadline: look up again, inside our bound.
                        Ok(Err(_)) | Err(_) if self.inner.clock.now_mono() < deadline => {}
                        Ok(Err(_)) | Err(_) => {
                            return not_yet("the bound passed while another caller's mint was in flight");
                        }
                    }
                }
            }
        }
    }

    async fn run(&self, host: &str, key: &str, binding: &str, deadline: Mono) -> Minted {
        let id = format!("{}{}", self.inner.policy.prefix, base32((self.inner.draw)()));
        let record =
            Record::Mapped { id: id.clone(), host: host.to_owned(), key: key.to_owned(), binding: binding.to_owned() };
        let mut misses = 0u32;
        loop {
            let Some(left) = self.left(deadline) else { return not_yet("the bound passed") };
            let at = self.state().tail;
            let call = self.inner.chain.append(&record, at, self.inner.policy.fence, inner(left));
            let appended = self.inner.clock.timeout(inner(left), call).await.unwrap_or(Appended::Unclear);
            match appended {
                Appended::Recorded { seq } => {
                    let mut state = self.state();
                    if seq == state.tail + 1 {
                        state.map.apply(&record);
                        state.tail = seq;
                    }
                    return Minted::Id(id);
                }
                Appended::Fenced => {
                    self.state().deposed = true;
                    return deposed();
                }
                Appended::Refused { why } => return not_yet(&format!("the chain refused the mapping: {why}")),
                Appended::Moved { .. } | Appended::Unclear => {}
            }
            // Read to the chain's tail, every page, and settle by value (rule 5).
            loop {
                let Some(left) = self.left(deadline) else { return not_yet("the bound passed reading the chain") };
                match self.read(left).await {
                    Ok(Some(true)) => break,
                    Ok(Some(false)) => continue,
                    Ok(None) => {}
                    Err(why) => return not_yet(&format!("the chain is broken: {why}")),
                }
                let jitter = self.state().draws.next();
                let wait = self.inner.policy.backoff.next_delay(misses, jitter).min(left);
                misses = misses.saturating_add(1);
                self.inner.clock.sleep(wait).await;
            }
            match self.state().map.settle(host, key, &id) {
                Settled::Ours => return Minted::Id(id),
                Settled::Theirs { id } => return Minted::Id(id),
                Settled::Absent => {}
            }
        }
    }

    /// Read one page past the fold's tail and apply it: `Some(true)` when the fold has reached the chain's tail,
    /// `Some(false)` when it moved but is behind, `None` when the read didn't answer or moved nothing, and the chain's
    /// why when it is broken.
    async fn read(&self, left: Duration) -> Result<Option<bool>, String> {
        let from = self.state().tail;
        let call = self.inner.chain.since(from, inner(left));
        match self.inner.clock.timeout(inner(left), call).await {
            Ok(Since::Read { records, through, tail }) => {
                let mut state = self.state();
                let moved = through > from;
                if !take(&mut state, from, &records, through) || (!moved && tail > from) {
                    return Ok(None);
                }
                Ok(Some(state.tail >= tail))
            }
            Ok(Since::Refused { why }) => Err(why),
            Ok(Since::Unclear) | Err(_) => Ok(None),
        }
    }

    fn left(&self, deadline: Mono) -> Option<Duration> {
        let now = self.inner.clock.now_mono();
        (now < deadline).then(|| deadline.saturating_since(now))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.inner.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Ends a flight its caller abandoned: settles it by its id, so its joiners look up again at once.
struct Release<'a> {
    maps: &'a IdMaps,
    at: &'a (String, String),
    flight: FlightId,
}

impl Drop for Release<'_> {
    fn drop(&mut self) {
        let mut state = self.maps.state();
        if state.flights.settle(self.at, self.flight).is_some() {
            state.answers.remove(&self.flight);
        }
    }
}

/// Apply a read of `(from, through]` to the fold: only when `from` is no later than its tail, each record past the
/// tail in order, then the tail to `through`. Never past a record it didn't apply.
fn take(state: &mut State, from: u64, records: &[(u64, Record)], through: u64) -> bool {
    if from > state.tail {
        return false;
    }
    for (seq, record) in records {
        if *seq > state.tail && *seq <= through {
            state.map.apply(record);
            state.tail = *seq;
        }
    }
    state.tail = state.tail.max(through);
    true
}

fn not_yet(why: &str) -> Minted {
    Minted::NotYet { why: why.to_owned() }
}

fn deposed() -> Minted {
    not_yet("deposed: a newer holder's record is on the chain; this host mints no more")
}

/// RFC 4648 base32, lowercase, unpadded: 26 characters for 128 bits.
fn base32(bytes: [u8; 16]) -> String {
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut out = String::with_capacity(26);
    let (mut buffer, mut bits) = (0u32, 0u32);
    for byte in bytes {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(char::from(ALPHABET[((buffer >> bits) & 31) as usize]));
        }
    }
    if bits > 0 {
        out.push(char::from(ALPHABET[((buffer << (5 - bits)) & 31) as usize]));
    }
    out
}

#[cfg(test)]
#[path = "idmap_host_tests.rs"]
mod tests;
