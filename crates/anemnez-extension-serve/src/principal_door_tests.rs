//! A call with no token judged by its door ([`ByDoor`]; ergon:M/keys-by-door, D m/94067): D's four, each a row, over
//! keys whose rollout rule refuses every call with no token, as a swarm's does once each instance has its key.

use std::sync::Arc;

use anemnez_clock::ManualClock;
use anemnez_extension::peer::Role;
use anemnez_extension::principal::{self, Refusal};
use prost::Message as _;

use crate::accepted::Judged;
use crate::digest::RequestMessage;
use crate::journal::{CALL_METHOD, EVENTS_METHOD, WATCH_METHOD};
use crate::log_events::FAR_NOT_HOUSE;
use crate::principal::{ByDoor, MemoryNonces, Verifier};
use crate::principal_tests::{AUDIENCE, OneKey, mint};

const TEAM: &str = anemnez_trust::ANEMNEZ_TEAM;

/// A verifier over the swarm's keys with the rollout closed (no call with no token admitted by it), judged by the door.
fn by_door(manual: &ManualClock) -> Verifier {
    by_door_rollout(manual, false)
}

/// [`by_door`], its keys' rollout rule `open` or not.
fn by_door_rollout(manual: &ManualClock, open: bool) -> Verifier {
    let clock = manual.clock();
    let keys = Arc::new(OneKey { absent_admitted: open, extra: Vec::new() });
    Verifier::new(AUDIENCE, clock.clone(), Arc::new(ByDoor::new(keys)), Arc::new(MemoryNonces::new(clock)))
}

/// A call to a log-face method with no token, from `judged`.
fn bare(judged: Option<Judged>) -> tonic::Request<crate::pb::WatchRequest> {
    let mut request = tonic::Request::new(crate::pb::WatchRequest::default());
    if let Some(judged) = judged {
        request.extensions_mut().insert(judged);
    }
    request
}

/// An `Events/Call` with no token asking `request` (hydramq-events' bytes), from `judged`, its message as the digest
/// layer hands it on.
fn bare_call(judged: Judged, request: Vec<u8>) -> tonic::Request<crate::pb::CallRequest> {
    let call = crate::pb::CallRequest { request };
    let message = bytes::Bytes::from(call.encode_to_vec());
    let mut request = tonic::Request::new(call);
    request.extensions_mut().insert(judged);
    request.extensions_mut().insert(RequestMessage(message));
    request
}

fn local(identifier: &str) -> Judged {
    Judged::signed(Role::Other, TEAM, identifier)
}

/// [reads-only]: a local caller with no token reads the Events face (Events, Watch, a Call that reads), and nothing
/// else: a Call whose kind isn't a read, and a product's own method, still need a token. Red with the door admitting
/// every local call whatever it does.
#[tokio::test]
async fn a_door_admits_a_local_read_with_no_token_and_never_a_write() {
    let manual = ManualClock::new();
    let verifier = by_door(&manual);
    let stoad = || Some(local("ai.anemnez.stoad"));
    for method in [WATCH_METHOD, EVENTS_METHOD] {
        assert!(verifier.check_grpc(method, &bare(stoad())).await.expect("a read").is_none(), "{method}");
    }
    let latest = hydramq_events::wire::latest_request("").expect("a latest");
    let read = bare_call(local("ai.anemnez.stoad"), latest);
    assert!(verifier.check_grpc(CALL_METHOD, &read).await.expect("a Call that reads").is_none());

    let unread = bare_call(local("ai.anemnez.stoad"), b"not a request".to_vec());
    let refused = verifier.check_grpc(CALL_METHOD, &unread).await.expect_err("a Call that may write");
    assert_eq!(refused.name(), "malformed", "{refused}");
    for write in ["/probe.Probe/Write", "/probe.Probe/ResetCursor"] {
        let refused = verifier.check_grpc(write, &bare(stoad())).await.expect_err("a product's own method");
        assert_eq!(refused, Refusal::Malformed("no principal token".into()), "{write}");
    }
}

/// [this-host-only]: a read with no token carried from another host is refused, whoever its preface or its own stamp
/// says it is, and while the rollout rule is open too; so is one on no judged connection: a door speaks only of this
/// host's caller. A far refusal says why in the log face's own words ([`FAR_NOT_HOUSE`]). Red with any judged peer
/// local, and with a far call left to the rollout rule.
#[tokio::test]
async fn a_carried_call_with_no_token_is_never_admitted_by_the_door() {
    let manual = ManualClock::new();
    for open in [false, true] {
        let verifier = by_door_rollout(&manual, open);
        for team in [TEAM, "OTHERTEAM1"] {
            let mut far = bare(Some(Judged::carried_from("01node-b", team, "ai.anemnez.agora")));
            // The call's own claim of who it is: it attributes, and lets nothing through.
            let claim = anemnez_extension::mcp::Stamp::new(Some("O".into()), None, None).to_metadata();
            let claim = tonic::metadata::MetadataValue::from_bytes(&claim);
            far.metadata_mut().insert_bin(anemnez_extension::mcp::STAMP_METADATA_KEY, claim);
            let refused = verifier.check_grpc(WATCH_METHOD, &far).await.expect_err("carried, no token");
            assert_eq!(refused.name(), "malformed", "{refused}");
            assert!(refused.to_string().contains(FAR_NOT_HOUSE), "rollout open {open}, {team}: {refused}");
        }
        let refused = verifier.check_grpc(WATCH_METHOD, &bare(None)).await.expect_err("no judged door");
        assert_eq!(refused.name(), "malformed", "{refused}");
        assert!(verifier.absent_by_caller().is_empty());
    }
}

/// A far caller whose token verifies reads, whatever team its preface names: the door's rule is never asked ahead of
/// the token (O's trap: `local_or_far_house` alone refuses it too). Red with the door's far rule judged first.
#[tokio::test]
async fn a_far_caller_with_a_good_token_is_never_refused_by_the_door() {
    let manual = ManualClock::new();
    let verifier = by_door(&manual);
    for (team, nonce) in [("OTHERTEAM1", 1), (TEAM, 2)] {
        let mut far = bare(Some(Judged::carried_from("01node-b", team, "ai.anemnez.agora")));
        far.extensions_mut().insert(crate::digest::RequestDigest([1; 32]));
        let token = mint(&manual, WATCH_METHOD, [1; 32], 60, nonce);
        far.metadata_mut().insert(principal::GRPC_METADATA_KEY, token.parse().expect("ascii"));
        let admitted = verifier.check_grpc(WATCH_METHOD, &far).await.expect("a good token reads from anywhere");
        assert!(admitted.is_some(), "{team}: verified, never absent");
    }
    assert!(verifier.absent_by_caller().is_empty());
}

/// Through the log face: a far house product with no token reads as its proven signature, never as an absent caller,
/// so the door never counts it; a far caller with neither a token nor that signature is refused by the SDK itself,
/// whatever the product's own Authorize would let through.
#[tokio::test(flavor = "multi_thread")]
async fn on_the_log_face_a_far_house_product_is_no_absent_caller_and_a_far_stranger_is_refused() {
    use crate::pb::events_server::Events as _;
    let dir = tempfile::tempdir().expect("a temp dir");
    let log_clock = ManualClock::new();
    let settings = hydramq_events::Settings::default();
    let log = hydramq_events::Events::open(&dir.path().join("log"), "ergond", "items", settings, &log_clock.clock());
    let manual = ManualClock::new();
    let verifier = by_door(&manual);
    let authorize = crate::log_events::Authorize::allow_all();
    let face =
        crate::log_events::LogEvents::new(Arc::new(log.expect("opens")), verifier.clone(), authorize, manual.clock());
    let latest = || hydramq_events::wire::latest_request("").expect("a latest");

    let house = Judged::carried_from("01node-b", TEAM, "ai.anemnez.agora");
    face.call(bare_call(house, latest())).await.expect("a far house product reads by its signature");
    assert!(verifier.absent_by_caller().is_empty(), "a proven house signature is no absent caller");

    let stranger = Judged::carried_from("01node-b", "OTHERTEAM1", "ai.anemnez.agora");
    let refused = face.call(bare_call(stranger, latest())).await.expect_err("neither a token nor a house signature");
    assert!(refused.message().contains(FAR_NOT_HOUSE), "{refused:?}");

    let local = face.call(bare_call(local("ai.anemnez.stoad"), latest())).await;
    assert!(local.is_ok(), "this host's reader with no token: {local:?}");
    let counted: Vec<_> = verifier.absent_by_caller().into_iter().map(|(_, caller, a)| (caller, a.count)).collect();
    assert_eq!(counted, [("ai.anemnez.stoad".to_owned(), 1)]);
}

/// [a-token-is-never-excused]: a local reader whose token is there and bad is refused by the token's own refusal, and
/// never falls back to its door, readable or not. Red with the door asked of every call.
#[tokio::test]
async fn a_bad_token_is_refused_and_never_falls_back_to_the_door() {
    let manual = ManualClock::new();
    let verifier = by_door(&manual);

    let mut foreign = bare(Some(local("ai.anemnez.agora")));
    foreign.extensions_mut().insert(crate::digest::RequestDigest([1; 32]));
    // A good token, but for another method: refused by the ladder, whatever the door.
    let token = mint(&manual, "/probe.Probe/Write", [1; 32], 60, 1);
    foreign.metadata_mut().insert(principal::GRPC_METADATA_KEY, token.parse().expect("ascii"));
    let refused = verifier.check_grpc(WATCH_METHOD, &foreign).await.expect_err("a bad token");
    assert_eq!(refused, Refusal::CallMismatch, "{refused}");

    let mut unreadable = bare(Some(local("ai.anemnez.agora")));
    let value = tonic::metadata::MetadataValue::try_from(&b"tok\xffen"[..]).expect("an opaque header value");
    unreadable.metadata_mut().insert(principal::GRPC_METADATA_KEY, value);
    let refused = verifier.check_grpc(WATCH_METHOD, &unreadable).await.expect_err("an unreadable token");
    assert_eq!(refused.name(), "malformed", "{refused}");
    assert!(verifier.absent_by_caller().is_empty(), "never counted as a call with no token");
}

/// [counted]: each call admitted with no token is counted by method and by caller, two callers apart; the per-method
/// sum stays as it was; and the count's watch moves on a new caller's first call, so Health says it by event
/// (ergon:M/bare-callers-said). Red with the count kept by method alone.
#[tokio::test]
async fn calls_with_no_token_are_counted_by_method_and_caller_and_the_watch_moves() {
    let manual = ManualClock::new();
    let verifier = by_door(&manual);
    let mut seen = verifier.absent_seen();
    assert_eq!(*seen.borrow_and_update(), 0);
    let stoad = || Some(local("ai.anemnez.stoad"));
    verifier.check_grpc(WATCH_METHOD, &bare(stoad())).await.expect("admitted");
    assert!(seen.has_changed().expect("the verifier holds the sender"), "moved on stoad's first call");
    assert_eq!(*seen.borrow_and_update(), 1);
    verifier.check_grpc(WATCH_METHOD, &bare(stoad())).await.expect("admitted");
    verifier.check_grpc(WATCH_METHOD, &bare(Some(local("ai.anemnez.agora")))).await.expect("admitted");
    assert!(seen.has_changed().expect("held"), "moved on agora's first call");
    assert_eq!(*seen.borrow_and_update(), 3);

    let by_caller: Vec<_> = verifier
        .absent_by_caller()
        .into_iter()
        .map(|(method, caller, absent)| (method, caller, absent.count))
        .collect();
    assert_eq!(
        by_caller,
        [
            (WATCH_METHOD.to_owned(), "ai.anemnez.agora".to_owned(), 1),
            (WATCH_METHOD.to_owned(), "ai.anemnez.stoad".to_owned(), 2),
        ]
    );
    let by_method: Vec<_> = verifier.absent_calls().into_iter().map(|(m, a)| (m, a.count)).collect();
    assert_eq!(by_method, [(WATCH_METHOD.to_owned(), 3)]);
}

/// Each caller is named as Health says it: a local peer by its code identifier, a carried one by its preface, and a
/// call on no judged connection as such. Pure.
#[test]
fn a_door_names_its_caller() {
    let caller = |judged: Option<Judged>| {
        let request = bare(judged);
        crate::principal::Door::of(WATCH_METHOD, &request).caller()
    };
    assert_eq!(caller(Some(local("ai.anemnez.stoad"))), "ai.anemnez.stoad");
    let far = Judged::carried_from("01node-b", TEAM, "ai.anemnez.agora");
    assert_eq!(caller(Some(far)), "ai.anemnez.agora via 01node-b");
    assert_eq!(caller(None), "unjudged");
}
