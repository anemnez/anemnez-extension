//! A plane whose product names no far rule (D m/83077; ergon:M/remote-plane-one-authorize, ergon:M/remote-plane-enforce):
//! a carried call to it refused remote-plane-no-far-rule with its fix once [`NO_FAR_RULE_ENFORCED`] is on, and counted,
//! said and admitted while it was off; its Health part; a local call never read.
//!
//! [`NO_FAR_RULE_ENFORCED`]: crate::plane::NO_FAR_RULE_ENFORCED

use anemnez_extension::peer::Role;

use crate::accepted::Judged;
use crate::pb;
use crate::plane::{ApiPlaneLayer, Claimed, Far, Reads};
use crate::plane_tests::{Seen, carried, judged, reaches};
use crate::serve_tests::land_descriptor_as;

const LAND: &str = "/h.v1.H/Land";

/// The part a plane with no far rule serves on `board`, as Health reads it: its state and detail.
fn no_rule_part(board: &crate::Board) -> Option<(i32, String)> {
    let parts = board.get().parts;
    parts.into_iter().find(|p| p.name == crate::plane::NO_FAR_RULE_PART).map(|p| (p.state, p.detail))
}

/// D m/83077 (ergon:M/remote-plane-one-authorize step 2), through the one path that decides: a carried call to a plane
/// with no far rule is refused remote-plane-no-far-rule once enforced, and counted then admitted while said; a local
/// call is never read; a plane with a far rule is untouched. SEEN RED with the plane judging no rule as before: the
/// carried call reached the service enforced.
#[tokio::test]
async fn a_carried_call_to_a_plane_with_no_far_rule_is_refused_enforced_and_counted_said() {
    let board =
        crate::Board::new(crate::journal::Journal::new("ab12cd34", 4, anemnez_clock::ManualClock::new().clock()));
    let reads = || ApiPlaneLayer::new(Reads::of(&land_descriptor_as(pb::Effect::Read, pb::Callers::Agent)));

    let enforced = reads().unruled_enforced(true);
    assert_eq!(reaches(&enforced, carried(Some("node-b")), LAND).await, (http::StatusCode::FORBIDDEN, false));
    assert_eq!(reaches(&enforced, judged(Role::Other), LAND).await, (http::StatusCode::OK, true), "local: untouched");
    let ruled = reads().far(Far::Named(&[LAND])).unruled_enforced(true);
    assert_eq!(reaches(&ruled, carried(Some("node-b")), LAND).await, (http::StatusCode::OK, true), "its own rule");

    let said = reads().unruled_enforced(false).unruled_on(&board);
    assert_eq!(no_rule_part(&board).map(|(s, _)| s), Some(pb::State::Serving as i32), "shown, none come yet");
    assert_eq!(reaches(&said, carried(Some("node-b")), LAND).await, (http::StatusCode::OK, true), "said: admitted");
    let (state, detail) = no_rule_part(&board).expect("the part");
    assert_eq!(state, pb::State::Degraded as i32, "its owner sees it");
    assert!(
        detail.starts_with("remote-plane-no-far-rule: 1 carried calls reached a plane with no far rule"),
        "{detail}"
    );
    assert!(detail.contains("node-b"), "where it came from: {detail}");
}

/// The refusal is the plane's one form: PERMISSION_DENIED, its name and its fix, the operator's to make.
#[tokio::test]
async fn no_far_rule_is_refused_by_name_with_its_fix() {
    use anemnez_extension::peer::REMOTE_PLANE_NO_FAR_RULE;
    let refused = crate::plane::refused(REMOTE_PLANE_NO_FAR_RULE, LAND);
    assert_eq!(refused.code(), tonic::Code::PermissionDenied);
    assert!(refused.message().starts_with("remote-plane-no-far-rule: "), "{}", refused.message());
    assert!(refused.message().contains("ApiFaces::far"), "its fix: {}", refused.message());
    let taught = crate::plane::taught(REMOTE_PLANE_NO_FAR_RULE, LAND);
    assert_eq!(taught.whose, anemnez_extension::teaching::Whose::Operator);
}

/// ergon:M/remote-plane-enforce, by the flag alone: a plane built as a product builds it, naming no far rule, refuses a
/// carried call remote-plane-no-far-rule with its fix before any service, and serves a local call to the same method.
/// SEEN RED with NO_FAR_RULE_ENFORCED off: the carried call reached the service.
#[tokio::test]
async fn a_carried_call_to_a_plane_with_no_far_rule_is_refused_and_a_local_one_served() {
    use tower_layer::Layer as _;
    use tower_service::Service as _;
    let unruled = ApiPlaneLayer::new(Reads::of(&land_descriptor_as(pb::Effect::Read, pb::Callers::Agent)));
    assert_eq!(unruled.far_rule(), None, "it names no far rule");
    let send = |judged: Judged| {
        let seen = Seen::<Claimed>::default();
        let mut service = unruled.layer(seen.clone());
        async move {
            let mut request = http::Request::builder()
                .uri(LAND)
                .header("content-type", "application/grpc")
                .body(tonic::body::empty_body())
                .expect("a request");
            request.extensions_mut().insert(judged);
            let response = service.call(request).await.expect("answered");
            (tonic::Status::from_header_map(response.headers()), seen.got().is_some())
        }
    };
    let (status, reached) = send(carried(Some("node-b"))).await;
    let status = status.expect("refused");
    assert!(!reached, "refused before any service");
    assert_eq!(status.code(), tonic::Code::PermissionDenied);
    assert!(status.message().starts_with("remote-plane-no-far-rule: "), "by name: {}", status.message());
    assert!(status.message().contains("ApiFaces::far"), "its fix: {}", status.message());
    let (status, reached) = send(judged(Role::Other)).await;
    assert_eq!((status.map(|s| s.code()), reached), (None, true), "a local call: served");
}

/// This release refuses: the flag every deciding path reads is on, since a day's census read clean on every host
/// (ergon:M/remote-plane-enforce; D m/83077 say-then-enforce-by-value).
#[test]
fn this_release_enforces() {
    const { assert!(crate::plane::NO_FAR_RULE_ENFORCED) };
}

/// E's should show-only-when-said (m/83164): far/no-rule is set when a line is due, its first and each tenfold, never
/// per call, so a busy plane never sorts its counts per request. SEEN RED with the part set on every call.
#[tokio::test]
async fn a_plane_with_no_far_rule_shows_its_part_only_when_a_line_is_due() {
    let board =
        crate::Board::new(crate::journal::Journal::new("ab12cd34", 4, anemnez_clock::ManualClock::new().clock()));
    let reads = ApiPlaneLayer::new(Reads::of(&land_descriptor_as(pb::Effect::Read, pb::Callers::Agent)));
    let said = reads.unruled_enforced(false).unruled_on(&board);
    let shown = |board: &crate::Board| no_rule_part(board).map(|(_, detail)| detail).unwrap_or_default();
    for _ in 0..9 {
        reaches(&said, carried(Some("node-b")), LAND).await;
    }
    assert!(shown(&board).contains(": 1 carried calls"), "set at the first, not since: {}", shown(&board));
    reaches(&said, carried(Some("node-b")), LAND).await;
    assert!(shown(&board).contains(": 10 carried calls"), "set at its tenfold: {}", shown(&board));
}
