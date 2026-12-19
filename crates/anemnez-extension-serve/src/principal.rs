//! Verifying a call's principal token: the whole ladder of substrate `docs/specs/PRINCIPAL_TOKEN.md`
//! §4, so every product runs every step, replay included (B, 2026-11-07).
//!
//! The kernel's [`anemnez_extension::principal`] runs the stateless steps (1 to 4 and 7). The two
//! that need state are the product's, and a [`Verifier`] takes both, never one without the other:
//!
//! - [`Keys`], steps 5 and 6: the issuer's record (`fabric.principals/<issuer>`), its attestation
//!   checked against a pinned host node. The verifier, not the product, picks the key from it and
//!   applies the retired-versus-revoked rule, so no product can reopen the backdating hole (B, D).
//! - [`Nonces`], step 8: the durable set of accepted `(issuer, nonce)` pairs. A nonce is durable
//!   before the method runs, because [`Verifier::verify`] answers only after [`Nonces::record`] has.
//!
//! The time is the injected clock's: the product's reading for steps 4 and 8, and the token's expiry
//! as a [`Mono`] deadline for a stream that must end at it.
//!
//! An issuer's record is read through the [`KeyCache`](crate::key_cache) machine: one read per issuer per
//! [`KEY_AGE`](crate::key_cache::KEY_AGE), one flight shared by every token waiting on it, its ages on `Host`. The
//! cache saves the read, never a check: each token is still checked against the record.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anemnez_clock::{Clock, Mono};

use crate::digest::RequestDigest;
use anemnez_extension::principal::{
    self, Claims, Expect, KEYS_WITHIN_MS, Lookup, MAX_TTL_MS, NONCE_WITHIN_MS, Refusal, SKEW_MS, Token,
};
use tokio::sync::watch;

use crate::key_cache::{FETCH_WITHIN, Flight, KeyCache, Settled, Step};

/// The issuer's record and step 5's rule live in the kernel (D, 2026-11-07); re-exported here so
/// nothing moves for this crate's users.
pub use anemnez_extension::principal::{KeyRecord, PublishedKey};

/// Steps 5 and 6: the issuer's published record, with its attestation checked.
#[tonic::async_trait]
pub trait Keys: Send + Sync + 'static {
    /// `issuer`'s record from `fabric.principals/<issuer>`, its attestation checked against the host
    /// node it names, which this product pins. The verifier picks the key from it.
    ///
    /// # Errors
    /// [`Refusal::UnknownKey`] when no record is published, [`Refusal::Unattested`] when its
    /// attestation does not check against a pinned node.
    async fn record(&self, issuer: &str) -> Result<KeyRecord, Refusal>;

    /// The rollout rule (PRINCIPAL_TOKEN §3, for every product): whether a call carrying NO token
    /// may still be admitted, which holds only while some Substrate instance in the swarm has no
    /// `fabric.principals` record yet. The default is `false`: a token is required. A product
    /// answers from Fabric's instance table and principals namespace, so the flip happens everywhere
    /// at once when the last instance gains a key. A token that IS present is always fully checked.
    async fn admit_absent(&self) -> bool {
        false
    }

    /// The rollout rule asked of one call that carries no token, `door` saying what that call shows of itself: its
    /// method, whether it reads the Events face, and the peer its accept judged. The verifier asks this, never
    /// [`Keys::admit_absent`] directly, and never for a call whose token header is present. The default is the rollout
    /// rule alone, blind to the door; [`ByDoor`] admits a local read by its door (D m/94067).
    async fn admit_absent_at(&self, _door: &Door<'_>) -> bool {
        self.admit_absent().await
    }
}

#[path = "principal_door.rs"]
mod door;
pub use door::{ByDoor, Door};

/// The public tier's keys for an extension alone, with no swarm and so no `fabric.principals` to read: no issuer has
/// a record, so a token that is present is refused `unknown-key`, and a call with none is admitted
/// ([`Keys::admit_absent`]). A swarm-placed product never picks it: `anemnez_service::principal_keys::keys` hands it the
/// swarm-backed keys when a swarm is handed, and this only when none is (D m/77174: a public trait, an internal backend,
/// and no product naming the backend).
///
/// SUNSET: Owner J; exit: every swarm-placed product builds its Verifier's keys with
/// `anemnez_service::principal_keys::keys` or `keys_standing` (released, anemnez-service 2b79856f), never `Unpublished`
/// directly. Minion, agora, artichoke and the product archetype have moved. Ten still construct it themselves, so on a
/// swarm they admit every call with no token: ergon and typhond (O), iris (I), stoa (A), herald (R), horai (L), ladon
/// and prosopon (N), themis (G), and fabricd (J, which reads its own replica, since its own socket is circular at boot).
/// Each is asked of its owner in Ergon. Ends 2027-01-31. Renewed by D's ruling (ergon:M/principal-sunset-renewed,
/// 2026-12-19), from 2026-12-23: most of the owners named here have been paused since 2026-12-18 by the User's capacity
/// order, so the nearer date could move no one and would only have stopped this repository's own heads. Each product
/// leaves this as part of its SDK 0.14 crossing, when it takes `keys_by_door` and mounts `bare_callers`, and nothing new
/// takes it meanwhile. Earlier: renewed by J (m/92759, from 2026-12-19, on M's census of 2026-12-14); moved by its owner
/// on 2026-12-07; renewed by M (2026-11-29) and K (2026-11-22) while the adoption
/// was unbuilt (J m/15234; D m/15228, E m/15226). Until then a product on this interim says so in Health
/// ([`UNPUBLISHED`]), and past the date the sunset row in proofs/quality is red by name.
pub struct Unpublished;

/// What a product on [`Unpublished`] says in Health, so the gap stays visible, not only logged (D).
pub const UNPUBLISHED: &str = "interim: no key lookup (fabric.principals is not read yet)";

#[tonic::async_trait]
impl Keys for Unpublished {
    async fn record(&self, _issuer: &str) -> Result<KeyRecord, Refusal> {
        Err(Refusal::UnknownKey)
    }

    async fn admit_absent(&self) -> bool {
        true
    }
}

/// Step 8: the product's durable set of accepted nonces.
#[tonic::async_trait]
pub trait Nonces: Send + Sync + 'static {
    /// Record `(issuer, nonce)` as accepted until `until_ms` (Unix milliseconds), durable before
    /// this answers. An implementation that writes to disk group-commits: nonces append, and one
    /// fsync covers a batch of a few milliseconds (PRINCIPAL_TOKEN §4).
    ///
    /// # Errors
    /// [`Refusal::Replay`] when the pair was accepted before and is still held.
    async fn record(&self, issuer: &str, nonce: [u8; 16], until_ms: i64) -> Result<(), Refusal>;
}

/// A [`Nonces`] held in memory: for tests, and never for a product, since a restart forgets it and
/// every upgrade under Fabric is a restart.
pub struct MemoryNonces {
    clock: Clock,
    held: Mutex<HashMap<(String, [u8; 16]), i64>>,
}

impl MemoryNonces {
    /// An empty set reading time from `clock`.
    pub fn new(clock: Clock) -> MemoryNonces {
        MemoryNonces { clock, held: Mutex::new(HashMap::new()) }
    }
}

#[tonic::async_trait]
impl Nonces for MemoryNonces {
    async fn record(&self, issuer: &str, nonce: [u8; 16], until_ms: i64) -> Result<(), Refusal> {
        let now = self.clock.now_wall().unix_millis();
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        held.retain(|_, until| *until >= now);
        let key = (issuer.to_owned(), nonce);
        if held.contains_key(&key) {
            return Err(Refusal::Replay);
        }
        held.insert(key, until_ms);
        Ok(())
    }
}

/// A token that passed every step.
#[derive(Debug, Clone)]
pub struct Admitted {
    /// What it says: who is calling, for whom.
    pub claims: Claims,
    /// Its expiry, as a deadline on the verifier's clock: a stream ends here.
    pub expires: Mono,
    /// Its digest, which is what a log keeps, never the token.
    pub digest: String,
}

/// Verifies a call's principal token for one product instance.
#[derive(Clone)]
pub struct Verifier {
    audience: String,
    clock: Clock,
    keys: Arc<dyn Keys>,
    nonces: Arc<dyn Nonces>,
    /// What the verifier counts by method: calls admitted with no token (by caller too), and each refusal's last line.
    seen: Arc<Mutex<Seen>>,
    /// How many calls have been admitted with no token, moved on each: what a Health follows by event
    /// ([`Verifier::absent_seen`]).
    absent_moved: Arc<watch::Sender<u64>>,
    /// Places for nonce writes still running, past their waits too ([`NONCE_WRITES_AT_MOST`]).
    writes: Arc<tokio::sync::Semaphore>,
    unanswered: Arc<Mutex<std::collections::BTreeMap<Lookup, Unanswered>>>,
    /// The key-record cache and each flight's waiters.
    cache: Arc<Mutex<Cached>>,
    /// Each method's fields its caller fills (`anemnez_field.filled = CALLER`), by path: [`Verifier::caller_fields`].
    callers: Arc<HashMap<String, Vec<(u32, String)>>>,
    /// Whether a value is the token's own caller: [`Verifier::caller_owns`], else [`own_caller`].
    owns: Owns,
}

/// A product's rule for whether a `CALLER` field's value names the token's caller.
type Owns = Arc<dyn Fn(&Claims, &str) -> bool + Send + Sync>;

/// The default rule for a `CALLER` field: its value is the token's delegation (the Role acting) when it has one, else
/// its subject, byte for byte.
#[must_use]
pub fn own_caller(claims: &Claims, value: &str) -> bool {
    let caller = if claims.delegation.is_empty() { &claims.subject } else { &claims.delegation };
    caller == value
}

/// The cache's machine and, for each flight in the air, what its waiters read the answer from.
#[derive(Default)]
struct Cached {
    machine: KeyCache,
    flights: HashMap<Flight, watch::Sender<Option<Result<KeyRecord, Refusal>>>>,
}

impl Cached {
    /// Clear flights past their deadline: each one's waiters are told Unclear.
    fn expire(&mut self, now: anemnez_clock::Host) {
        for (_, flight) in self.machine.expire(now) {
            if let Some(waiters) = self.flights.remove(&flight) {
                waiters.send_replace(Some(Err(Refusal::LookupUnanswered(Lookup::Keys))));
            }
        }
    }
}

/// How far past a flight's deadline its waiters wait: the outer of the two nested bounds.
const WAITER_MARGIN: Duration = Duration::from_millis(100);

/// How many nonce writes may run at once, a write past its wait included. Past it a token is refused
/// `lookup-unanswered` (`nonce-writes-held`) at once, so a stalled disk becomes refusals, never a pile of tasks
/// (E m/15590).
pub const NONCE_WRITES_AT_MOST: usize = 64;

/// Lookups of one kind that didn't answer: what Health and a product's doctor name beside
/// [`Verifier::absent_calls`], so bounds too tight for a real swarm show up and are raised by measure (D m/15589).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unanswered {
    /// How many.
    pub count: u64,
    /// The newest, Unix milliseconds.
    pub last_ms: i64,
}

/// How often a refusal of one (method, name) is said, at most: the rest are counted into the next line.
pub const REFUSED_SAID_EVERY: Duration = Duration::from_secs(60);

/// What the verifier counts, under its one lock: each (method, caller)'s calls admitted with no token, and each (method,
/// refusal name)'s last line with the refusals since it ([`REFUSED_SAID_EVERY`]).
#[derive(Debug, Default)]
struct Seen {
    absent: HashMap<(String, String), Absent>,
    said: HashMap<(String, &'static str), Said>,
}

/// When a (method, refusal)'s last line was said, and how many refusals of it went unsaid since.
#[derive(Debug, Clone, Copy)]
struct Said {
    at: Mono,
    since: u64,
}

/// Calls to one method admitted without a token, under the rollout rule: what Health and a
/// product's doctor name, so the gap is visible rather than only logged (D).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Absent {
    /// How many.
    pub count: u64,
    /// The newest, Unix milliseconds.
    pub last_ms: i64,
}

impl Verifier {
    /// A verifier for `audience` (`<contract>@<major>/<instance id>`), reading time from `clock`.
    pub fn new(audience: impl Into<String>, clock: Clock, keys: Arc<dyn Keys>, nonces: Arc<dyn Nonces>) -> Verifier {
        Verifier {
            audience: audience.into(),
            clock,
            keys,
            nonces,
            seen: Arc::default(),
            absent_moved: Arc::new(watch::Sender::new(0)),
            writes: Arc::new(tokio::sync::Semaphore::new(NONCE_WRITES_AT_MOST)),
            unanswered: Arc::default(),
            cache: Arc::default(),
            callers: Arc::default(),
            owns: Arc::new(own_caller),
        }
    }

    /// Check the fields `methods` say their caller fills (`anemnez_field.filled = CALLER`, CONTRACT.md
    /// `#a-field-may-say-who-fills-it`): [`Self::verify_grpc`] then refuses `caller-field-not-yours` a call whose value
    /// in one isn't its token's own caller, whichever face sent it (D m/83881 caller-never-trusted). The SDK hands its
    /// product's methods in, so no product wires it.
    #[must_use]
    pub fn caller_fields(mut self, methods: &[anemnez_extension::descriptor::Method]) -> Verifier {
        let callers = methods
            .iter()
            .map(|m| (m.path.clone(), anemnez_extension::filled::caller_fields(&m.input)))
            .filter(|(_, fields)| !fields.is_empty())
            .collect();
        self.callers = Arc::new(callers);
        self
    }

    /// The product's own rule for whether a `CALLER` field's value is the token's caller, for a product whose names
    /// aren't the token's (a lane name for an agent's address): in place of [`own_caller`].
    #[must_use]
    pub fn caller_owns(mut self, owns: impl Fn(&Claims, &str) -> bool + Send + Sync + 'static) -> Verifier {
        self.owns = Arc::new(owns);
        self
    }

    /// The clock the verifier reads.
    pub fn clock(&self) -> &Clock {
        &self.clock
    }

    /// Every step of the ladder, in order, for a call to `method` whose body digests to `body`. It
    /// answers only once the nonce is durable, so the method never runs on a token not yet recorded.
    ///
    /// # Errors
    /// The first step's [`Refusal`].
    pub async fn verify(&self, token: &str, method: &str, body: &[u8; 32]) -> Result<Admitted, Refusal> {
        let verified = self.ladder(token, method, body).await;
        if let Err(Refusal::LookupUnanswered(lookup)) = &verified {
            self.count_unanswered(*lookup);
        }
        verified
    }

    /// Lookups that didn't answer, by kind, with how often and how lately.
    pub fn unanswered_lookups(&self) -> Vec<(Lookup, Unanswered)> {
        let unanswered = self.unanswered.lock().unwrap_or_else(PoisonError::into_inner);
        unanswered.iter().map(|(l, u)| (*l, *u)).collect()
    }

    fn count_unanswered(&self, lookup: Lookup) {
        let now = self.clock.now_wall().unix_millis();
        let mut unanswered = self.unanswered.lock().unwrap_or_else(PoisonError::into_inner);
        let seen = unanswered.entry(lookup).or_insert(Unanswered { count: 0, last_ms: now });
        seen.count += 1;
        seen.last_ms = now;
    }

    /// `issuer`'s record for a token naming `key_id`, through the cache: held, refused, or read by one flight every
    /// waiter joins, each waiter bounded by the flight's deadline ([`FETCH_WITHIN`]).
    async fn key_record(&self, issuer: &str, key_id: &str) -> Result<KeyRecord, Refusal> {
        let waiting = {
            let mut cached = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            let now = self.clock.now_host();
            cached.expire(now);
            match cached.machine.lookup(issuer, key_id, now) {
                Step::Use(record) => return Ok(record),
                Step::Refuse(why) => return Err(why),
                Step::Join(flight) => match cached.flights.get(&flight) {
                    Some(waiters) => waiters.subscribe(),
                    None => return Err(Refusal::LookupUnanswered(Lookup::Keys)),
                },
                Step::Fetch(flight) => {
                    let (waiters, waiting) = watch::channel(None);
                    cached.flights.insert(flight, waiters);
                    self.fly(issuer.to_owned(), flight);
                    waiting
                }
            }
        };
        let mut waiting = waiting;
        // The flight's own deadline answers its waiters; this outer bound, a little longer (nested bounds, inner
        // shorter), holds only if the flight's task never does (rule 4).
        let answered = self.clock.timeout(FETCH_WITHIN + WAITER_MARGIN, waiting.wait_for(Option::is_some)).await;
        match answered {
            Ok(Ok(answer)) => answer.clone().unwrap_or(Err(Refusal::LookupUnanswered(Lookup::Keys))),
            // The flight ended unanswered, or not within its deadline: Unclear, by name.
            Ok(Err(_)) | Err(_) => Err(Refusal::LookupUnanswered(Lookup::Keys)),
        }
    }

    /// Read `issuer`'s record as `flight`, on a task of its own so a caller that hangs up never takes the read from
    /// the others waiting on it; bounded by the flight's deadline, its answer settled through the machine.
    fn fly(&self, issuer: String, flight: Flight) {
        let (keys, clock, cache) = (Arc::clone(&self.keys), self.clock.clone(), Arc::clone(&self.cache));
        tokio::spawn(async move {
            let answer = match clock.timeout(FETCH_WITHIN, keys.record(&issuer)).await {
                Ok(answer) => answer,
                Err(_) => Err(Refusal::LookupUnanswered(Lookup::Keys)),
            };
            let mut cached = cache.lock().unwrap_or_else(PoisonError::into_inner);
            let now = clock.now_host();
            let told = match cached.machine.fetched(&issuer, flight, answer, now) {
                Settled::Answered(answer) => answer,
                // Gone past its deadline or replaced: its waiters were told Unclear, or are told it now.
                Settled::Dropped => Err(Refusal::LookupUnanswered(Lookup::Keys)),
            };
            if let Some(waiters) = cached.flights.remove(&flight) {
                waiters.send_replace(Some(told));
            }
            cached.expire(now);
        });
    }

    async fn ladder(&self, token: &str, method: &str, body: &[u8; 32]) -> Result<Admitted, Refusal> {
        let parsed = principal::decode(token)?;
        let now_ms = self.clock.now_wall().unix_millis();
        parsed.admit(&Expect { audience: &self.audience, method, body, now_ms })?;
        let claims = &parsed.claims;
        // Through the cache, bounded on the handed clock (rule 4; D m/15580): an issuer's keys that don't answer are
        // Unclear, refused by name, never admitted.
        let record = self.key_record(&claims.issuer, &claims.key_id).await?;
        if record.issuer != claims.issuer {
            return Err(Refusal::Unattested);
        }
        parsed.verify(record.key_for(&claims.key_id, claims.issued_ms)?)?;
        // Held for MAX_TTL + SKEW past its issue, the sum of the two named constants, so changing
        // either can never open a replay window.
        let hold = i64::try_from(MAX_TTL_MS + SKEW_MS).unwrap_or(i64::MAX);
        // Bound the wait, never the write: the record runs to its end on a task of its own, so a nonce written past
        // the bound still lands, and the token, refused as Unclear, is retried only fresh (D m/15580).
        // Writes past their waits are capped: a full cap refuses at once, never queues (E m/15590).
        let Ok(place) = Arc::clone(&self.writes).try_acquire_owned() else {
            return Err(Refusal::LookupUnanswered(Lookup::NonceWritesHeld));
        };
        let nonces = Arc::clone(&self.nonces);
        let (issuer, nonce, until) =
            (claims.issuer.clone(), claims.nonce, as_i64(claims.issued_ms).saturating_add(hold));
        let write = tokio::spawn(async move {
            let recorded = nonces.record(&issuer, nonce, until).await;
            drop(place);
            recorded
        });
        match self.clock.timeout(Duration::from_millis(NONCE_WITHIN_MS), write).await {
            Ok(Ok(recorded)) => recorded?,
            // The write's task ended without answering (it panicked or was cancelled): it may have landed partway,
            // so its outcome is unknown, never a replay (rule 5; E m/15590, D m/15589).
            Ok(Err(_)) => return Err(Refusal::LookupUnanswered(Lookup::NonceLost)),
            Err(_) => return Err(Refusal::LookupUnanswered(Lookup::Nonce)),
        }
        let left = as_i64(claims.expires_ms).saturating_sub(now_ms).max(0);
        Ok(Admitted {
            claims: parsed.claims.clone(),
            expires: self.clock.now_mono() + Duration::from_millis(u64::try_from(left).unwrap_or(0)),
            digest: Token::digest(token),
        })
    }

    /// [`Self::verify_grpc`], with the rollout rule: a call carrying no token is admitted (`None`)
    /// only while [`Keys::admit_absent_at`] says so for its [`Door`], and counted by method and caller
    /// ([`Self::absent_calls`], [`Self::absent_by_caller`]).
    ///
    /// # Errors
    /// The step's [`Refusal`] ([`status`] makes it a gRPC status); an absent token outside the
    /// rollout is `malformed`.
    pub async fn check_grpc<M>(&self, method: &str, request: &tonic::Request<M>) -> Result<Option<Admitted>, Refusal> {
        let judged = self.judge_absent_or_grpc(method, request).await;
        if let Err(refusal) = &judged {
            self.refused(method, refusal);
        }
        judged
    }

    async fn judge_absent_or_grpc<M>(
        &self,
        method: &str,
        request: &tonic::Request<M>,
    ) -> Result<Option<Admitted>, Refusal> {
        // Absent means no header at all: one that is present but unreadable is a token, and is refused malformed
        // below, never admitted as absent (rule 5; K's Themis `value` no, 2026-11-17).
        // Whether the rollout admits a call with no token is the keys source's answer too, so it is bounded the same:
        // unanswered, the call isn't admitted, and is refused as Unclear (E m/15590).
        if matches!(carried(request), Carried::Absent) {
            let door = Door::of(method, request);
            let within = Duration::from_millis(KEYS_WITHIN_MS);
            let Ok(admitted) = self.clock.timeout(within, self.keys.admit_absent_at(&door)).await else {
                self.count_unanswered(Lookup::Keys);
                return Err(Refusal::LookupUnanswered(Lookup::Keys));
            };
            if admitted {
                self.count_absent(method, door.caller());
                return Ok(None);
            }
            if door.far() {
                // Why, by the log face's own words, so a far reader refused here reads as one refused there.
                let far = crate::log_events::FAR_NOT_HOUSE;
                return Err(Refusal::Malformed(format!("no principal token, and {far}")));
            }
        }
        self.judge_grpc(method, request).await.map(Some)
    }

    /// A refused call's line, at WARN, with the method, the refusal's name and its reason (H direct m/6). The reason is
    /// the refusal's own words, which name a step, a length or a field and never the token, so the line is safe to
    /// keep. Bounded (J m/88515 [warn-is-bounded]): the first refusal of each (method, name) is said at once; the
    /// ones after it within [`REFUSED_SAID_EVERY`] are counted, and said as `unsaid` on the line of the first
    /// refusal of that kind once the interval has passed, with that refusal's own reason. A caller retrying a stale
    /// or forged token in a loop leaves a line a minute, never one a call.
    fn refused(&self, method: &str, refusal: &Refusal) {
        let now = self.clock.now_mono();
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let said = &mut seen.said;
        let key = (method.to_owned(), refusal.name());
        let quiet = match said.get_mut(&key) {
            None => {
                said.insert(key, Said { at: now, since: 0 });
                0
            }
            Some(last) if now.saturating_since(last.at) < REFUSED_SAID_EVERY => {
                last.since += 1;
                return;
            }
            Some(last) => {
                let quiet = last.since;
                *last = Said { at: now, since: 0 };
                quiet
            }
        };
        drop(seen);
        tracing::warn!(
            method,
            refusal = refusal.name(),
            why = %refusal,
            unsaid = quiet,
            "a call's principal token was refused"
        );
    }

    /// One call to `method` admitted with no token, from `caller`: counted, and the count's watch moved.
    fn count_absent(&self, method: &str, caller: String) {
        let now = self.clock.now_wall().unix_millis();
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let seen = seen.absent.entry((method.to_owned(), caller)).or_insert(Absent { count: 0, last_ms: now });
        seen.count += 1;
        seen.last_ms = now;
        self.absent_moved.send_modify(|count| *count += 1);
    }

    /// The methods called without a token, with how often and how lately: each method's callers summed
    /// ([`Self::absent_by_caller`] has them apart).
    pub fn absent_calls(&self) -> Vec<(String, Absent)> {
        let mut calls: std::collections::BTreeMap<String, Absent> = std::collections::BTreeMap::new();
        for (method, _, absent) in self.absent_by_caller() {
            let sum = calls.entry(method).or_insert(Absent { count: 0, last_ms: absent.last_ms });
            sum.count += absent.count;
            sum.last_ms = sum.last_ms.max(absent.last_ms);
        }
        calls.into_iter().collect()
    }

    /// The calls admitted without a token by method and caller ([`Door::caller`]), with how often and how lately,
    /// sorted: who still calls bare, so a Health says when Agora, stoad or a CLI stops (ergon:M/bare-callers-said).
    pub fn absent_by_caller(&self) -> Vec<(String, String, Absent)> {
        let seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let mut calls: Vec<_> = seen.absent.iter().map(|((m, c), a)| (m.clone(), c.clone(), *a)).collect();
        drop(seen);
        calls.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        calls
    }

    /// How many calls have been admitted without a token, moving on each one, a new method or caller's first
    /// included: what a Health follows to say [`Self::absent_by_caller`] by event, never by a poll.
    #[must_use]
    pub fn absent_seen(&self) -> watch::Receiver<u64> {
        self.absent_moved.subscribe()
    }

    /// [`Self::verify`] for a gRPC call: the token from the `anemnez-principal` metadata key, and the
    /// body digest the [`crate::digest::DigestLayer`] took over the request message's bytes exactly as
    /// received, below tonic's codec (D). A request without that digest (a method the layer does not
    /// cover, a compressed frame) is refused `malformed`, never verified against a re-encoding.
    ///
    /// # Errors
    /// The step's [`Refusal`] ([`status`] makes it a gRPC status).
    pub async fn verify_grpc<M>(&self, method: &str, request: &tonic::Request<M>) -> Result<Admitted, Refusal> {
        let judged = self.judge_grpc(method, request).await;
        if let Err(refusal) = &judged {
            self.refused(method, refusal);
        }
        judged
    }

    async fn judge_grpc<M>(&self, method: &str, request: &tonic::Request<M>) -> Result<Admitted, Refusal> {
        let token = match carried(request) {
            Carried::Absent => return Err(Refusal::Malformed("no principal token".into())),
            Carried::Unreadable => return Err(Refusal::Malformed("the principal token isn't visible ASCII".into())),
            Carried::Token(token) => token,
        };
        let RequestDigest(body) = *request.extensions().get::<RequestDigest>().ok_or_else(|| {
            // Its message came inside another call's: the token is bound to a request this plane never saw.
            let why = if request.extensions().get::<crate::plane::ThroughAnother>().is_some() {
                "its token binds a request, and one asked for through another call carries none: call the method directly"
            } else {
                "no request digest: serve the method through DigestLayer, uncompressed"
            };
            Refusal::Malformed(why.into())
        })?;
        let admitted = self.verify(token, method, &body).await?;
        if let Some(fields) = self.callers.get(method) {
            let message = request.extensions().get::<crate::digest::RequestMessage>().ok_or_else(|| {
                Refusal::Malformed("no request message: serve the method through DigestLayer, uncompressed".into())
            })?;
            let owns = |value: &str| (self.owns)(&admitted.claims, value);
            anemnez_extension::filled::caller_fields_admit(&message.0, fields, owns)
                .map_err(Refusal::CallerFieldNotYours)?;
        }
        Ok(admitted)
    }
}

/// What a gRPC call carries under the `anemnez-principal` key: three states, so no reader can take an unreadable
/// header for an absent one (E m/15582).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carried<'a> {
    /// No header at all: the only call the rollout rule may admit.
    Absent,
    /// A header that isn't visible ASCII: a token, refused `malformed`.
    Unreadable,
    /// A token, as text.
    Token(&'a str),
}

/// What `request` carries under the `anemnez-principal` key. [`Verifier::check_grpc`] decides on it; a product reads
/// it only to log or echo a token already checked.
pub fn carried<M>(request: &tonic::Request<M>) -> Carried<'_> {
    match request.metadata().get(principal::GRPC_METADATA_KEY) {
        None => Carried::Absent,
        Some(value) => value.to_str().map_or(Carried::Unreadable, Carried::Token),
    }
}

/// A token refusal as a gRPC status: the message is the refusal's name, then its detail (`malformed: no principal
/// token`), the house form a reader matches by the name before the colon. The detail names a step, a length or a
/// field, never the token (PRINCIPAL_TOKEN §4), so a caller learns which of a refusal's reasons it met (H direct m/6).
/// A lookup that didn't answer is UNAVAILABLE (Unclear: retried with a fresh token); the four others a caller may
/// retry with a fresh token are UNAUTHENTICATED; the four that mean the token was altered or reused are
/// PERMISSION_DENIED; a malformed one is INVALID_ARGUMENT.
pub fn status(refusal: &Refusal) -> tonic::Status {
    let code = match refusal {
        Refusal::Malformed(_) => tonic::Code::InvalidArgument,
        Refusal::LookupUnanswered(_) => tonic::Code::Unavailable,
        r if r.retryable() => tonic::Code::Unauthenticated,
        _ => tonic::Code::PermissionDenied,
    };
    tonic::Status::new(code, refusal.to_string())
}

fn as_i64(ms: u64) -> i64 {
    i64::try_from(ms).unwrap_or(i64::MAX)
}
