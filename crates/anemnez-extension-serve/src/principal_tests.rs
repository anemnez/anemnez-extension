//! The principal ladder, run whole by the serving face, on a `ManualClock`.

use std::sync::Arc;
use std::time::Duration;

use anemnez_clock::ManualClock;
use anemnez_extension::principal::{self, Claims, Refusal};
use anemnez_extension::signed::{self, Alg};
use tokio::sync::oneshot;

use crate::principal::{Keys, MemoryNonces, Nonces, Verifier, status};

pub(crate) const AUDIENCE: &str = "typhon@1/01a1b2c3";
pub(crate) const ISSUER: &str = "01substrate";
const SEED: [u8; 32] = [7; 32];
const METHOD: &str = "/anemnez.extension.v1.Events/Events";

/// One issuer's record: the test key live, plus whatever else a test adds.
pub(crate) struct OneKey {
    pub(crate) absent_admitted: bool,
    pub(crate) extra: Vec<crate::PublishedKey>,
}

pub(crate) fn published(seed: &[u8; 32]) -> crate::PublishedKey {
    let key = signed::public_key(Alg::Ed25519, seed);
    crate::PublishedKey {
        key_id: principal::key_id(&key),
        alg: "ed25519".into(),
        key,
        made_at_ms: 1_767_225_600_000,
        retired_at_ms: None,
        revoked_at_ms: None,
    }
}

#[tonic::async_trait]
impl Keys for OneKey {
    async fn record(&self, issuer: &str) -> Result<crate::KeyRecord, Refusal> {
        if issuer != ISSUER {
            return Err(Refusal::UnknownKey);
        }
        let mut keys = vec![published(&SEED)];
        keys.extend(self.extra.iter().cloned());
        Ok(crate::KeyRecord { issuer: ISSUER.into(), keys })
    }

    async fn admit_absent(&self) -> bool {
        self.absent_admitted
    }
}

pub(crate) fn verifier(manual: &ManualClock, absent_admitted: bool) -> Verifier {
    let clock = manual.clock();
    Verifier::new(
        AUDIENCE,
        clock.clone(),
        Arc::new(OneKey { absent_admitted, extra: Vec::new() }),
        Arc::new(MemoryNonces::new(clock)),
    )
}

/// A token for `method` with `body`, living `life` seconds from the clock's now (issued and
/// expires in ms).
pub(crate) fn mint(manual: &ManualClock, method: &str, body: [u8; 32], life: u64, nonce: u8) -> String {
    mint_on(&manual.clock(), method, body, life, nonce)
}

/// [`mint`], at `clock`'s wall: for a clock that isn't a ManualClock's (the simulation's).
pub(crate) fn mint_on(clock: &anemnez_clock::Clock, method: &str, body: [u8; 32], life: u64, nonce: u8) -> String {
    let now = u64::try_from(clock.now_wall().unix_millis()).expect("after 1970");
    let claims = Claims {
        issuer: ISSUER.into(),
        key_id: principal::key_id(&signed::public_key(Alg::Ed25519, &SEED)),
        subject: "agent:quorra".into(),
        delegation: String::new(),
        audience: AUDIENCE.into(),
        method: method.into(),
        body,
        issued_ms: now,
        expires_ms: now + life * 1_000,
        nonce: [nonce; 16],
    };
    principal::mint(&claims, &SEED).expect("mints")
}

/// The whole ladder admits a good token, and its expiry is a deadline on the injected clock.
#[tokio::test]
async fn a_good_token_passes_every_step_and_expires_on_the_injected_clock() {
    let manual = ManualClock::new();
    let v = verifier(&manual, false);
    let token = mint(&manual, METHOD, [1; 32], 120, 1);
    let admitted = v.verify(&token, METHOD, &[1; 32]).await.expect("admitted");
    assert_eq!(admitted.claims.subject, "agent:quorra");
    assert_eq!(admitted.expires, manual.now() + Duration::from_secs(120));
    assert_eq!(admitted.digest, principal::Token::digest(&token));
}

/// Step 8: a token accepted once is refused `replay` the second time, and replay is never retryable.
#[tokio::test]
async fn a_token_accepted_once_is_refused_replay_after() {
    let manual = ManualClock::new();
    let v = verifier(&manual, false);
    let token = mint(&manual, METHOD, [1; 32], 120, 1);
    v.verify(&token, METHOD, &[1; 32]).await.expect("admitted once");
    let again = v.verify(&token, METHOD, &[1; 32]).await.expect_err("refused");
    assert_eq!(again, Refusal::Replay);
    assert_eq!(status(&again).code(), tonic::Code::PermissionDenied);
    assert_eq!(status(&again).message(), "replay");
}

/// Each step refuses by its own name, under the code that says whether to retry.
#[tokio::test]
async fn each_step_refuses_by_its_own_name() {
    let manual = ManualClock::new();
    let v = verifier(&manual, false);
    let named = |r: Refusal| (status(&r).code(), r.name());

    let wrong_method = v.verify(&mint(&manual, "/other.v1.X/Y", [1; 32], 60, 2), METHOD, &[1; 32]).await;
    assert_eq!(named(wrong_method.expect_err("refused")), (tonic::Code::PermissionDenied, "call-mismatch"));

    let wrong_body = v.verify(&mint(&manual, METHOD, [1; 32], 60, 3), METHOD, &[2; 32]).await;
    assert_eq!(named(wrong_body.expect_err("refused")), (tonic::Code::PermissionDenied, "call-mismatch"));

    let other = Verifier::new(
        "herald@2/01other",
        manual.clock(),
        Arc::new(OneKey { absent_admitted: false, extra: Vec::new() }),
        Arc::new(MemoryNonces::new(manual.clock())),
    );
    let not_ours = other.verify(&mint(&manual, METHOD, [1; 32], 60, 4), METHOD, &[1; 32]).await;
    assert_eq!(named(not_ours.expect_err("refused")), (tonic::Code::Unauthenticated, "not-for-you"));

    let stale = mint(&manual, METHOD, [1; 32], 60, 5);
    manual.advance(Duration::from_secs(60 + 31)).await;
    let late = v.verify(&stale, METHOD, &[1; 32]).await;
    let late = late.expect_err("refused");
    assert_eq!(named(late.clone()), (tonic::Code::Unauthenticated, "expired"));
    // A call's own `expired` is never a watch's renewal: no END_METADATA_KEY rides it (A m/25170, D m/25187).
    assert!(status(&late).metadata().get(anemnez_extension::refusal::END_METADATA_KEY).is_none());

    let garbage = v.verify("not a token", METHOD, &[1; 32]).await;
    assert_eq!(status(&garbage.expect_err("refused")).code(), tonic::Code::InvalidArgument);
}

/// A key the issuer never published is `unknown-key`; a signature by another key is `bad-signature`.
#[tokio::test]
async fn an_unpublished_key_is_unknown_and_a_forged_signature_is_bad() {
    let manual = ManualClock::new();
    let v = verifier(&manual, false);
    let now = u64::try_from(manual.clock().now_wall().unix_millis()).expect("after 1970");
    let mut claims = Claims {
        issuer: ISSUER.into(),
        key_id: principal::key_id(&signed::public_key(Alg::Ed25519, &[9; 32])),
        subject: "agent:quorra".into(),
        delegation: String::new(),
        audience: AUDIENCE.into(),
        method: METHOD.into(),
        body: [1; 32],
        issued_ms: now,
        expires_ms: now + 60_000,
        nonce: [6; 16],
    };
    let unknown = principal::mint(&claims, &[9; 32]).expect("mints");
    assert_eq!(v.verify(&unknown, METHOD, &[1; 32]).await.expect_err("refused"), Refusal::UnknownKey);

    // The published key's id, signed by another key.
    claims.key_id = principal::key_id(&signed::public_key(Alg::Ed25519, &SEED));
    claims.nonce = [7; 16];
    let forged = principal::mint(&claims, &[9; 32]).expect("mints");
    assert_eq!(v.verify(&forged, METHOD, &[1; 32]).await.expect_err("refused"), Refusal::BadSignature);
}

/// A nonce store that parks until released, to see what the verifier waits for.
struct Parked {
    gate: tokio::sync::Mutex<Option<oneshot::Receiver<()>>>,
}

#[tonic::async_trait]
impl Nonces for Parked {
    async fn record(&self, _: &str, _: [u8; 16], _: i64) -> Result<(), Refusal> {
        if let Some(rx) = self.gate.lock().await.take() {
            let _ = rx.await;
        }
        Ok(())
    }
}

/// a-nonce-is-durable-before-the-method-runs: the verifier answers only after the nonce store has,
/// so a method never runs on a token whose nonce is not yet recorded.
#[tokio::test]
async fn the_verifier_answers_only_after_the_nonce_is_recorded() {
    let manual = ManualClock::new();
    let (release, gate) = oneshot::channel();
    let v = Verifier::new(
        AUDIENCE,
        manual.clock(),
        Arc::new(OneKey { absent_admitted: false, extra: Vec::new() }),
        Arc::new(Parked { gate: tokio::sync::Mutex::new(Some(gate)) }),
    );
    let token = mint(&manual, METHOD, [1; 32], 60, 8);
    let verifying = tokio::spawn(async move { v.verify(&token, METHOD, &[1; 32]).await });
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    assert!(!verifying.is_finished(), "admitted before the nonce was durable");
    release.send(()).expect("released");
    assert!(verifying.await.expect("joins").is_ok());
}

/// The rollout rule: a call with no token is admitted only while `admit_absent` says so, and is
/// counted by method; a call that carries a token is always fully checked.
#[tokio::test]
async fn an_absent_token_is_admitted_only_under_the_rollout_rule_and_counted() {
    let manual = ManualClock::new();
    let bare = || tonic::Request::new(crate::pb::EventsRequest::default());

    let strict = verifier(&manual, false);
    let refused = strict.check_grpc(METHOD, &bare()).await.expect_err("refused");
    assert_eq!(status(&refused).code(), tonic::Code::InvalidArgument);
    assert!(strict.absent_calls().is_empty());

    let rollout = verifier(&manual, true);
    assert!(rollout.check_grpc(METHOD, &bare()).await.expect("admitted").is_none());
    assert!(rollout.check_grpc(METHOD, &bare()).await.expect("admitted").is_none());
    let calls = rollout.absent_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!((calls[0].0.as_str(), calls[0].1.count), (METHOD, 2));

    let mut forged = bare();
    forged.metadata_mut().insert(principal::GRPC_METADATA_KEY, "garbage".parse().expect("ascii"));
    let checked = rollout.check_grpc(METHOD, &forged).await.expect_err("a present token is checked");
    assert_eq!(status(&checked).code(), tonic::Code::InvalidArgument);
}

/// A token header that is present but not visible ASCII is a token, refused `malformed` by name, never read as
/// absent and admitted by the rollout rule (rule 5: an unreadable value is never absent).
#[tokio::test]
async fn an_unreadable_token_header_is_refused_never_admitted_as_absent() {
    let manual = ManualClock::new();
    let rollout = verifier(&manual, true);
    let mut unreadable = tonic::Request::new(crate::pb::EventsRequest::default());
    let value = tonic::metadata::MetadataValue::try_from(&b"tok\xffen"[..]).expect("an opaque header value");
    unreadable.metadata_mut().insert(principal::GRPC_METADATA_KEY, value);
    let refused = rollout.check_grpc(METHOD, &unreadable).await.expect_err("refused, never admitted as absent");
    assert_eq!((status(&refused).code(), refused.name()), (tonic::Code::InvalidArgument, "malformed"));
    assert!(rollout.absent_calls().is_empty(), "never counted as a call without a token");
}

/// A token for the test call, signed by `seed`, issued at `issued_ms` (Unix milliseconds).
fn signed_at(seed: &[u8; 32], issued_ms: u64, nonce: u8) -> String {
    let claims = Claims {
        issuer: ISSUER.into(),
        key_id: principal::key_id(&signed::public_key(Alg::Ed25519, seed)),
        subject: "agent:quorra".into(),
        delegation: String::new(),
        audience: AUDIENCE.into(),
        method: METHOD.into(),
        body: [1; 32],
        issued_ms,
        expires_ms: issued_ms + 60_000,
        nonce: [nonce; 16],
    };
    principal::mint(&claims, seed).expect("mints")
}

/// PRINCIPAL_TOKEN §7: a token signed with a REVOKED key is refused even when its `issued` is
/// backdated before `revoked_at`; a token issued before a RETIRED key's `retired_at` is accepted, and
/// one issued after it is refused. The rule is the crate's, so every product applies it alike.
#[tokio::test]
async fn a_revoked_key_refuses_even_a_backdated_token_and_a_retired_key_only_later_ones() {
    let manual = ManualClock::new();
    let now = u64::try_from(manual.clock().now_wall().unix_millis()).expect("after 1970");
    let (rotated, stolen) = ([21; 32], [22; 32]);
    let mut retired = published(&rotated);
    retired.retired_at_ms = Some(now);
    let mut revoked = published(&stolen);
    revoked.revoked_at_ms = Some(now);
    let v = Verifier::new(
        AUDIENCE,
        manual.clock(),
        Arc::new(OneKey { absent_admitted: false, extra: vec![retired, revoked] }),
        Arc::new(MemoryNonces::new(manual.clock())),
    );

    let backdated = signed_at(&stolen, now - 10_000, 1);
    assert_eq!(
        v.verify(&backdated, METHOD, &[1; 32]).await.expect_err("refused"),
        Refusal::UnknownKey,
        "a revoked key's issued is the thief's to write"
    );
    let before = signed_at(&rotated, now - 10_000, 2);
    assert!(v.verify(&before, METHOD, &[1; 32]).await.is_ok(), "issued before the rotation");
    let after = signed_at(&rotated, now, 3);
    assert_eq!(
        v.verify(&after, METHOD, &[1; 32]).await.expect_err("refused"),
        Refusal::UnknownKey,
        "issued at or after the rotation"
    );
}

/// A unit slip fails loudly (D): a record time in seconds where milliseconds belong is implausible,
/// and the record is refused `unattested` rather than compared off by a thousand.
#[tokio::test]
async fn a_record_time_in_the_wrong_unit_is_refused_as_implausible() {
    let manual = ManualClock::new();
    let now = u64::try_from(manual.clock().now_wall().unix_millis()).expect("after 1970");
    let rotated = [23; 32];
    let mut in_secs = published(&rotated);
    in_secs.retired_at_ms = Some(now / 1_000);
    let v = Verifier::new(
        AUDIENCE,
        manual.clock(),
        Arc::new(OneKey { absent_admitted: false, extra: vec![in_secs] }),
        Arc::new(MemoryNonces::new(manual.clock())),
    );
    let token = signed_at(&rotated, now + 10_000, 1);
    assert_eq!(
        v.verify(&token, METHOD, &[1; 32]).await.expect_err("refused"),
        Refusal::Unattested,
        "a milliseconds retired_at would otherwise never retire the key"
    );
}

/// The shared interim key lookup: a present token is refused, since no issuer has a record yet, and a call without
/// one is admitted by the rollout rule.
#[tokio::test]
async fn the_interim_lookup_refuses_a_token_and_admits_its_absence() {
    let manual = ManualClock::new();
    let v = Verifier::new(
        AUDIENCE,
        manual.clock(),
        Arc::new(crate::Unpublished),
        Arc::new(MemoryNonces::new(manual.clock())),
    );
    let refused = v.verify(&mint(&manual, METHOD, [1; 32], 60, 1), METHOD, &[1; 32]).await;
    assert_eq!(refused.err(), Some(Refusal::UnknownKey));
    assert!(crate::Unpublished.admit_absent().await, "the rollout rule admits a call without a token");
}

/// Keys whose lookup never answers.
struct Silent;

#[tonic::async_trait]
impl Keys for Silent {
    async fn record(&self, _issuer: &str) -> Result<crate::KeyRecord, Refusal> {
        std::future::pending().await
    }

    async fn admit_absent(&self) -> bool {
        true
    }
}

/// A nonce store whose write is held until the test lets it go, then records: the write runs to its end.
struct Held {
    release: tokio::sync::Mutex<Option<oneshot::Receiver<()>>>,
    recorded: Arc<std::sync::atomic::AtomicBool>,
    /// Said once the write has run to its end, so a row waits on that event, never on a count of yields.
    landed: Arc<tokio::sync::Notify>,
}

#[tonic::async_trait]
impl Nonces for Held {
    async fn record(&self, _issuer: &str, _nonce: [u8; 16], _until_ms: i64) -> Result<(), Refusal> {
        if let Some(release) = self.release.lock().await.take() {
            let _ = release.await;
        }
        self.recorded.store(true, std::sync::atomic::Ordering::SeqCst);
        self.landed.notify_one();
        Ok(())
    }
}

/// D m/15580 (rule 4): an issuer's keys that never answer are refused `lookup-unanswered` (keys) at
/// KEYS_WITHIN_MS on the handed clock, UNAVAILABLE, and the call is never admitted.
#[tokio::test(flavor = "multi_thread")]
async fn a_keys_lookup_that_never_answers_is_refused_lookup_unanswered() {
    use anemnez_extension::principal::{KEYS_WITHIN_MS, Lookup};
    let manual = ManualClock::new();
    let clock = manual.clock();
    let silent = Verifier::new(AUDIENCE, clock.clone(), Arc::new(Silent), Arc::new(MemoryNonces::new(clock)));
    let token = mint(&manual, METHOD, [1; 32], 60, 1);
    let started = manual.clock().now_mono();
    let verify = silent.verify(&token, METHOD, &[1; 32]);
    let (refused, fired) = manual.run_until(verify, Duration::from_secs(10)).await.expect("answered at its bound");
    assert_eq!(refused.expect_err("never admitted"), Refusal::LookupUnanswered(Lookup::Keys));
    assert_eq!(fired, [started + Duration::from_millis(KEYS_WITHIN_MS)], "the lookup's bound, and only it");
    let status = status(&Refusal::LookupUnanswered(Lookup::Keys));
    assert_eq!((status.code(), status.message()), (tonic::Code::Unavailable, "lookup-unanswered: keys"));
}

/// D m/15580 (rules 4 and 5): a nonce write held past NONCE_WITHIN_MS is refused `lookup-unanswered` (nonce), never
/// admitted, and the write itself runs to its end once let go: only the wait is bounded.
// One thread: the keys' flight and the nonce write each run to their park before the clock moves. On several, the
// clock could move past the waiter's outer bound before the flight's own was parked (1 in 100 runs, more on a loaded
// gate host).
#[tokio::test(flavor = "current_thread")]
async fn a_nonce_write_held_past_its_bound_is_refused_and_still_lands() {
    use anemnez_extension::principal::{Lookup, NONCE_WITHIN_MS};
    use std::sync::atomic::{AtomicBool, Ordering};
    let manual = ManualClock::new();
    let clock = manual.clock();
    let (let_go, release) = oneshot::channel();
    let recorded = Arc::new(AtomicBool::new(false));
    let landed = Arc::new(tokio::sync::Notify::new());
    let held = Held {
        release: tokio::sync::Mutex::new(Some(release)),
        recorded: Arc::clone(&recorded),
        landed: Arc::clone(&landed),
    };
    let keys = Arc::new(OneKey { absent_admitted: false, extra: Vec::new() });
    let verifier = Verifier::new(AUDIENCE, clock, keys, Arc::new(held));
    let token = mint(&manual, METHOD, [1; 32], 60, 2);
    let started = manual.clock().now_mono();
    let verify = verifier.verify(&token, METHOD, &[1; 32]);
    let (refused, fired) = manual.run_until(verify, Duration::from_secs(10)).await.expect("answered at its bound");
    assert_eq!(fired, [started + Duration::from_millis(NONCE_WITHIN_MS)], "the nonce wait's bound, and only it");
    assert_eq!(refused.expect_err("never admitted"), Refusal::LookupUnanswered(Lookup::Nonce));
    assert!(!recorded.load(Ordering::SeqCst), "still held when the caller was answered");
    let_go.send(()).expect("the write is still waiting");
    // The write's own word that it landed, within a hang guard on real time: a count of yields ran out on a loaded
    // gate host before the write's task was scheduled (2 in 10 workspace runs at 64 threads).
    let landed = anemnez_clock::Clock::system().timeout(Duration::from_secs(10), landed.notified()).await;
    assert!(landed.is_ok() && recorded.load(Ordering::SeqCst), "the write never ran to its end once let go");
}

/// E m/15582: what a call carries is three states, so an unreadable header is never read as absent.
#[test]
fn a_call_carries_a_token_nothing_or_something_unreadable() {
    use crate::principal::{Carried, carried};
    let mut request = tonic::Request::new(crate::pb::EventsRequest::default());
    assert_eq!(carried(&request), Carried::Absent);
    request.metadata_mut().insert(principal::GRPC_METADATA_KEY, "tok".parse().expect("ascii"));
    assert_eq!(carried(&request), Carried::Token("tok"));
    let value = tonic::metadata::MetadataValue::try_from(&b"tok\xffen"[..]).expect("an opaque header value");
    request.metadata_mut().insert(principal::GRPC_METADATA_KEY, value);
    assert_eq!(carried(&request), Carried::Unreadable);
}

/// A nonce store whose record panics.
struct Panics;

#[tonic::async_trait]
impl Nonces for Panics {
    async fn record(&self, _issuer: &str, _nonce: [u8; 16], _until_ms: i64) -> Result<(), Refusal> {
        panic!("the store's write fell over");
    }
}

/// A nonce store whose every write waits for good: a stalled disk.
/// A nonce store whose every write never ends, and which says each time one starts: the keys have answered by then,
/// so a row moves time only after that event (E m/33551), never while the key lookup is still in flight.
#[derive(Default)]
struct Stalled {
    started: tokio::sync::Notify,
}

#[tonic::async_trait]
impl Nonces for Stalled {
    async fn record(&self, _issuer: &str, _nonce: [u8; 16], _until_ms: i64) -> Result<(), Refusal> {
        self.started.notify_one();
        std::future::pending().await
    }
}

fn keyed(manual: &ManualClock, nonces: Arc<dyn Nonces>) -> Verifier {
    Verifier::new(AUDIENCE, manual.clock(), Arc::new(OneKey { absent_admitted: false, extra: Vec::new() }), nonces)
}

/// E m/15590 (rule 5): a nonce write whose task panics has an unknown outcome: refused `lookup-unanswered`
/// (nonce-lost), retried fresh, never `replay`, which would say the token was reused.
#[tokio::test(flavor = "multi_thread")]
async fn a_nonce_write_that_panics_is_unanswered_never_replay() {
    use anemnez_extension::principal::Lookup;
    let manual = ManualClock::new();
    let verifier = keyed(&manual, Arc::new(Panics));
    let token = mint(&manual, METHOD, [1; 32], 60, 3);
    // The manual clock never moves here, so the write's bound can't fire before its task's panic is joined: the
    // outcome is the lost write's, by construction, never a race with the bound (prova flagged it FLAKY under load
    // when run_until advanced the clock). A real-time bound on the test itself guards a hang.
    let verify = verifier.verify(&token, METHOD, &[1; 32]);
    let refused = anemnez_clock::Clock::system().timeout(Duration::from_secs(10), verify).await.expect("answered");
    let refused = refused.expect_err("never admitted");
    assert_eq!(refused, Refusal::LookupUnanswered(Lookup::NonceLost));
    assert_eq!(status(&refused).code(), tonic::Code::Unavailable, "Unclear, never PERMISSION_DENIED");
    assert_eq!(
        verifier.unanswered_lookups().iter().map(|(l, u)| (*l, u.count)).collect::<Vec<_>>(),
        [(Lookup::NonceLost, 1)]
    );
}

/// E m/15590: nonce writes still running past their waits are capped. With the cap held by a stalled store, the
/// next token is refused `lookup-unanswered` (nonce-writes-held) at once, before any wait, and each is counted.
#[tokio::test(flavor = "multi_thread")]
async fn a_stalled_store_fills_the_write_cap_and_the_next_token_is_refused_at_once() {
    use crate::principal::NONCE_WRITES_AT_MOST;
    use anemnez_extension::principal::{Lookup, NONCE_WITHIN_MS};
    // Time moves only by event (E m/33551): once a write has started, the keys have answered, and once its bound is the
    // one timer pending, the clock moves exactly that far. Driven by run_until, the clock moved while the key lookup was
    // still in flight on a loaded gate host, and the keys' bound fired first (lookup-unanswered keys).
    const GUARD: Duration = Duration::from_secs(60);
    let system = anemnez_clock::Clock::system();
    let manual = ManualClock::new();
    let stalled = Arc::new(Stalled::default());
    let nonces: Arc<dyn Nonces> = Arc::clone(&stalled) as Arc<dyn Nonces>;
    let verifier = Arc::new(keyed(&manual, nonces));
    for n in 0..NONCE_WRITES_AT_MOST {
        let token = mint(&manual, METHOD, [1; 32], 60, u8::try_from(n).expect("under 256"));
        let verifying = Arc::clone(&verifier);
        let mut verify = tokio::spawn(async move { verifying.verify(&token, METHOD, &[1; 32]).await });
        let started = system.timeout(GUARD, stalled.started.notified()).await.is_ok();
        let parked = manual.until_waiting(1, GUARD).await;
        manual.advance(Duration::from_millis(NONCE_WITHIN_MS)).await;
        let answered = system.timeout(GUARD, &mut verify).await;
        assert!(started && parked, "write {n} started, then waited on its bound");
        let refused = answered.expect("answered at its bound").expect("joins");
        assert_eq!(refused.expect_err("never admitted"), Refusal::LookupUnanswered(Lookup::Nonce), "write {n}");
    }
    // The cap is full: the next token is refused with the clock never moved, so it waited on nothing.
    let token = mint(&manual, METHOD, [1; 32], 60, 200);
    let refused = system.timeout(GUARD, verifier.verify(&token, METHOD, &[1; 32])).await.expect("refused at once");
    assert_eq!(refused.expect_err("refused"), Refusal::LookupUnanswered(Lookup::NonceWritesHeld));
    let counted: Vec<_> = verifier.unanswered_lookups().iter().map(|(l, u)| (*l, u.count)).collect();
    assert_eq!(counted, [(Lookup::Nonce, NONCE_WRITES_AT_MOST as u64), (Lookup::NonceWritesHeld, 1)]);
}

/// Keys whose rollout answer never comes.
struct SilentRollout;

#[tonic::async_trait]
impl Keys for SilentRollout {
    async fn record(&self, _issuer: &str) -> Result<crate::KeyRecord, Refusal> {
        Err(Refusal::UnknownKey)
    }

    async fn admit_absent(&self) -> bool {
        std::future::pending().await
    }
}

/// E m/15590: whether a call with no token may be admitted is the keys source's answer, bounded the same. Unanswered,
/// the call is refused `lookup-unanswered` (keys), never admitted as absent, and counted.
#[tokio::test(flavor = "multi_thread")]
async fn a_rollout_answer_that_never_comes_admits_nothing() {
    use anemnez_extension::principal::{KEYS_WITHIN_MS, Lookup};
    let manual = ManualClock::new();
    let clock = manual.clock();
    let verifier = Verifier::new(AUDIENCE, clock.clone(), Arc::new(SilentRollout), Arc::new(MemoryNonces::new(clock)));
    let bare = tonic::Request::new(crate::pb::EventsRequest::default());
    let started = manual.clock().now_mono();
    let (refused, fired) =
        manual.run_until(verifier.check_grpc(METHOD, &bare), Duration::from_secs(10)).await.expect("answered");
    assert_eq!(refused.expect_err("never admitted"), Refusal::LookupUnanswered(Lookup::Keys));
    assert_eq!(fired, [started + Duration::from_millis(KEYS_WITHIN_MS)]);
    assert!(verifier.absent_calls().is_empty(), "never counted as admitted without a token");
    assert_eq!(
        verifier.unanswered_lookups().iter().map(|(l, u)| (*l, u.count)).collect::<Vec<_>>(),
        [(Lookup::Keys, 1)]
    );
}

/// The issuer's record, counting reads, revocable, and held until let go when `gate` is set.
struct Counted {
    reads: std::sync::atomic::AtomicU32,
    revoked: std::sync::atomic::AtomicBool,
    gate: Option<tokio::sync::Notify>,
}

impl Counted {
    fn new(gated: bool) -> Arc<Counted> {
        Arc::new(Counted {
            reads: std::sync::atomic::AtomicU32::new(0),
            revoked: std::sync::atomic::AtomicBool::new(false),
            gate: gated.then(tokio::sync::Notify::new),
        })
    }

    fn reads(&self) -> u32 {
        self.reads.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[tonic::async_trait]
impl Keys for Counted {
    async fn record(&self, _issuer: &str) -> Result<crate::KeyRecord, Refusal> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Some(gate) = &self.gate {
            gate.notified().await;
        }
        let mut key = published(&SEED);
        if self.revoked.load(std::sync::atomic::Ordering::SeqCst) {
            key.revoked_at_ms = Some(key.made_at_ms + 1);
        }
        Ok(crate::KeyRecord { issuer: ISSUER.into(), keys: vec![key] })
    }
}

fn counted_verifier(manual: &ManualClock, keys: &Arc<Counted>) -> Verifier {
    let clock = manual.clock();
    let keys: Arc<dyn Keys> = Arc::clone(keys) as Arc<dyn Keys>;
    Verifier::new(AUDIENCE, clock.clone(), keys, Arc::new(MemoryNonces::new(clock)))
}

/// E 3 (KeyCache): tokens from one issuer at once make one read of its record, and later tokens within KEY_AGE none.
#[tokio::test(flavor = "multi_thread")]
async fn tokens_at_once_from_one_issuer_make_one_read() {
    let manual = ManualClock::new();
    let keys = Counted::new(false);
    let verifier = counted_verifier(&manual, &keys);
    let asks: Vec<_> = (1..=20u8)
        .map(|n| {
            let (verifier, token) = (verifier.clone(), mint(&manual, METHOD, [1; 32], 60, n));
            tokio::spawn(async move { verifier.verify(&token, METHOD, &[1; 32]).await })
        })
        .collect();
    for ask in asks {
        assert!(ask.await.expect("joins").is_ok(), "admitted");
    }
    assert_eq!(keys.reads(), 1, "one read for twenty tokens");
    let later = mint(&manual, METHOD, [1; 32], 60, 99);
    assert!(verifier.verify(&later, METHOD, &[1; 32]).await.is_ok());
    assert_eq!(keys.reads(), 1, "and none within KEY_AGE");
}

/// D 2 (KeyCache): a read that hangs answers every token waiting on it Unclear at the flight's deadline, by name, and
/// the next token reads afresh.
#[tokio::test(flavor = "multi_thread")]
async fn tokens_waiting_on_a_hung_read_are_unclear_at_its_deadline() {
    use anemnez_extension::principal::Lookup;
    let manual = ManualClock::new();
    let keys = Counted::new(true);
    let verifier = counted_verifier(&manual, &keys);
    let waiting = futures_util::future::join_all((1..=5u8).map(|n| {
        let (verifier, token) = (verifier.clone(), mint(&manual, METHOD, [1; 32], 60, n));
        async move { verifier.verify(&token, METHOD, &[1; 32]).await }
    }));
    let (answers, _) = manual.run_until(waiting, Duration::from_secs(10)).await.expect("answered at the deadline");
    for answer in answers {
        assert_eq!(answer.map(|_| ()), Err(Refusal::LookupUnanswered(Lookup::Keys)), "Unclear, by name");
    }
    assert_eq!(keys.reads(), 1, "the waiters joined one flight");
}

/// E 1 (KeyCache): a host asleep past KEY_AGE, Mono standing still, wakes and reads the record again, so a revoke
/// published while it slept is seen. Red if the age were read on Mono.
#[tokio::test(flavor = "multi_thread")]
async fn a_host_asleep_past_the_key_age_reads_the_record_again_and_sees_a_revoke() {
    let manual = ManualClock::new();
    let keys = Counted::new(false);
    let verifier = counted_verifier(&manual, &keys);
    assert!(verifier.verify(&mint(&manual, METHOD, [1; 32], 300, 1), METHOD, &[1; 32]).await.is_ok());
    keys.revoked.store(true, std::sync::atomic::Ordering::SeqCst);
    manual.sleep_host(crate::key_cache::KEY_AGE + Duration::from_secs(1));
    let woke = mint(&manual, METHOD, [1; 32], 300, 2);
    assert_eq!(
        verifier.verify(&woke, METHOD, &[1; 32]).await.map(|_| ()),
        Err(Refusal::UnknownKey),
        "the revoke is seen"
    );
    assert_eq!(keys.reads(), 2, "read again on waking");
}

/// A refusal's status says which of its reasons the caller met, in the house form `name: detail`, so a caller refused
/// `malformed` learns whether it sent no token, an unreadable one, or reached a method no digest covers, or asked for it through another call (H direct m/6:
/// three lanes guessed for half an hour at a bare "malformed"). The token's own bytes never appear. Red with the
/// message as the name alone.
#[tokio::test]
async fn a_refusal_says_which_reason_and_never_the_token() {
    let manual = ManualClock::new();
    let closed = verifier(&manual, false);
    let absent = tonic::Request::new(crate::pb::EventsRequest::default());
    let refused = closed.check_grpc(METHOD, &absent).await.expect_err("no token outside the rollout");
    let said = status(&refused);
    assert_eq!((said.code(), said.message()), (tonic::Code::InvalidArgument, "malformed: no principal token"));

    let mut unreadable = tonic::Request::new(crate::pb::EventsRequest::default());
    let value = tonic::metadata::MetadataValue::try_from(&b"zqx\xffzqx"[..]).expect("an opaque header value");
    unreadable.metadata_mut().insert(principal::GRPC_METADATA_KEY, value);
    let refused = closed.check_grpc(METHOD, &unreadable).await.expect_err("refused");
    let said = status(&refused);
    assert_eq!(said.message(), "malformed: the principal token isn't visible ASCII");
    assert!(!said.message().contains("zqx"), "the token's bytes never appear");

    let mut through = tonic::Request::new(crate::pb::EventsRequest::default());
    through.metadata_mut().insert(principal::GRPC_METADATA_KEY, "a-token".parse().expect("ascii"));
    let undigested = closed.check_grpc(METHOD, &through).await.expect_err("refused");
    assert!(status(&undigested).message().starts_with("malformed: no request digest"), "{undigested:?}");
    through.extensions_mut().insert(crate::plane::ThroughAnother);
    let refused = closed.check_grpc(METHOD, &through).await.expect_err("refused");
    let said = status(&refused);
    assert!(
        said.message().contains("asked for through another call carries none"),
        "what happened: {}",
        said.message()
    );

    let mut garbled = tonic::Request::new(crate::pb::EventsRequest::default());
    // A digest, so the call reaches decode (E m/88516 [rows-reach-decode]); `~` is outside base64url.
    garbled.extensions_mut().insert(crate::digest::RequestDigest([0; 32]));
    garbled.metadata_mut().insert(principal::GRPC_METADATA_KEY, "secretlooking~token".parse().expect("ascii"));
    let refused = closed.check_grpc(METHOD, &garbled).await.expect_err("refused");
    let said = status(&refused);
    assert_eq!(said.message(), "malformed: not base64url at byte 13");
    assert!(!said.message().contains("secret") && !said.message().contains('~'), "{}", said.message());
}

/// Every event's fields, as `name=value` lines, for the one test thread that set it as its default.
#[derive(Clone, Default)]
struct Lines(Arc<std::sync::Mutex<Vec<String>>>);

impl tracing::Subscriber for Lines {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        struct Fields(Vec<String>);
        impl tracing::field::Visit for Fields {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0.push(format!("{}={value:?}", field.name()));
            }
            fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
                self.0.push(format!("{}={value}", field.name()));
            }
        }
        let mut fields = Fields(vec![format!("level={}", event.metadata().level())]);
        event.record(&mut fields);
        self.0.lock().expect("the lines").push(fields.0.join(" "));
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// A call refused at the trust boundary leaves one WARN line naming the method, the refusal and its reason, and never
/// the token, so an operator reads why by value instead of guessing (H direct m/6: miniond logged nothing for a refused
/// call). An admitted call leaves none. Red with check_grpc logging nothing.
#[tokio::test]
async fn a_refused_call_leaves_one_line_and_never_the_token() {
    let lines = Lines::default();
    let _default = tracing::subscriber::set_default(lines.clone());
    let manual = ManualClock::new();
    let closed = verifier(&manual, false);
    let mut garbled = tonic::Request::new(crate::pb::EventsRequest::default());
    // A digest, so the call reaches decode (E m/88516 [rows-reach-decode]); `~` is outside base64url.
    garbled.extensions_mut().insert(crate::digest::RequestDigest([0; 32]));
    garbled.metadata_mut().insert(principal::GRPC_METADATA_KEY, "secretlooking~token".parse().expect("ascii"));
    closed.check_grpc(METHOD, &garbled).await.expect_err("refused");
    let rollout = verifier(&manual, true);
    rollout.check_grpc(METHOD, &tonic::Request::new(crate::pb::EventsRequest::default())).await.expect("admitted");

    let said = lines.0.lock().expect("the lines").clone();
    assert_eq!(said.len(), 1, "one line, for the refused call alone: {said:?}");
    let line = &said[0];
    assert!(line.contains("level=WARN") && line.contains(&format!("method={METHOD}")), "{line}");
    assert!(line.contains("refusal=malformed") && line.contains("why=malformed: not base64url at byte 13"), "{line}");
    assert!(!line.contains("secret") && !line.contains('~'), "the token never appears: {line}");
}

/// A caller retrying a forged or stale token in a loop leaves a line a minute, never one a call (J m/88515
/// [warn-is-bounded]): 1,000 refusals of one kind within a minute leave one line, and the first after the minute says
/// the 999 it didn't. Red with a line for every refusal.
#[tokio::test]
async fn a_thousand_refusals_in_a_minute_leave_one_line_and_count_the_rest() {
    let lines = Lines::default();
    let _default = tracing::subscriber::set_default(lines.clone());
    let manual = ManualClock::new();
    let closed = verifier(&manual, false);
    let absent = tonic::Request::new(crate::pb::EventsRequest::default());
    for _ in 0..1000 {
        closed.check_grpc(METHOD, &absent).await.expect_err("refused");
    }
    assert_eq!(lines.0.lock().expect("the lines").len(), 1, "one line for the first minute's thousand");

    manual.advance(crate::principal::REFUSED_SAID_EVERY).await;
    closed.check_grpc(METHOD, &absent).await.expect_err("refused");
    let said = lines.0.lock().expect("the lines").clone();
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said[1].contains("unsaid=999") && said[1].contains("refusal=malformed"), "{}", said[1]);
}
