//! A method asked about through another call is judged as a direct call of it (D m/104533 (b)): one caller, one method,
//! one answer, however it is reached.

use std::sync::{Arc, Mutex};

use anemnez_extension::caller::{self, Accept, Presented, Principal, Token};
use anemnez_extension::mcp::STAMP_METADATA_KEY;
use anemnez_extension::options::Permission;
use anemnez_extension::peer::{Code, Role};
use anemnez_extension::visible::{Granted, Grants, NoGrants, Party};
use bytes::Bytes;
use tonic::body::BoxBody;
use tower_layer::Layer as _;
use tower_service::Service as _;

use super::AsDirect;
use crate::per_caller::{HeldTo, Visible};
use crate::plane::{ApiPlaneLayer, BoundDecided, CarriedBound, Claimed, Far, ProductCallers, Reads};
use crate::plane_tests::{Handler, carried, judged};
use crate::reply_cap::ReplyCapLayer;
use crate::reply_cap::tests::{capped_descriptor, reply};
use crate::resource::tests::{OPEN, forge, framed, host};
use crate::resource::{Resource, ResourceLayer, Resources, resource_of};
use crate::serve_tests::{descriptor_of, land_descriptor_as, land_options};
use crate::{Judged, pb};

const LAND: &str = "/h.v1.H/Land";

/// The carrying call: a read every role reaches, so each row's refusal is the asked method's own.
const CARRIER: &str = "/anemnez.extension.v1.Describe/Get";

/// A call to `path` from `judged`, stamped or not, through `plane`: the request its handler got, or the refusal.
async fn arrived(
    plane: &ApiPlaneLayer,
    judged: Judged,
    stamped: bool,
    path: &str,
) -> Result<tonic::Request<()>, String> {
    let kept: Arc<Mutex<Option<http::request::Parts>>> = Arc::default();
    let keeping = Arc::clone(&kept);
    let keeps = Handler::new(move |request| {
        *keeping.lock().expect("kept") = Some(request.into_parts().0);
        http::Response::new(tonic::body::empty_body())
    });
    let mut request = http::Request::builder()
        .uri(path)
        .header("content-type", "application/grpc")
        .header("grpc-timeout", "5S")
        .body(tonic::body::empty_body())
        .expect("a request");
    if stamped {
        let mut metadata = tonic::metadata::MetadataMap::new();
        metadata.insert_bin(STAMP_METADATA_KEY, tonic::metadata::MetadataValue::from_bytes(b"stamp"));
        request.headers_mut().extend(metadata.into_headers());
    }
    request.extensions_mut().insert::<Judged>(judged);
    let response = plane.layer(keeps).call(request).await.expect("answered");
    let kept = kept.lock().expect("kept").take();
    match kept {
        Some(parts) => {
            let metadata = tonic::metadata::MetadataMap::from_headers(parts.headers);
            Ok(tonic::Request::from_parts(metadata, parts.extensions, ()))
        }
        None => Err(tonic::Status::from_header_map(response.headers()).expect("refused").message().to_owned()),
    }
}

/// [`LAND`] asked about by [`CARRIER`]'s handler, for the caller who called it.
async fn asked(plane: &ApiPlaneLayer, judged: Judged, stamped: bool) -> Result<tonic::Request<Bytes>, String> {
    let carrier = arrived(plane, judged, stamped, CARRIER).await.expect("the carrier is a read");
    let direct = AsDirect::of(&carrier).expect("admitted by a plane");
    direct.judge(&carrier, LAND, Bytes::from_static(b"\x0a\x01x")).map_err(|status| status.message().to_owned())
}

/// One call, one judgment: for each caller and each way a method is kept from one, asking about it answers what calling
/// it answers, word for word, and an admitted one carries the same permission. Red with the visible rule, the withheld
/// rule or the far rule left out of what is asked.
#[tokio::test]
async fn a_method_asked_about_is_answered_as_a_direct_call_of_it_is() {
    let mut unstated = land_options(pb::Effect::Write, pb::Callers::Agent);
    unstated.stated_by = vec!["jobs_served".into()];
    let descriptors = [
        ("an agent's write", land_descriptor_as(pb::Effect::Write, pb::Callers::Agent)),
        ("the owner's", land_descriptor_as(pb::Effect::Write, pb::Callers::Owner)),
        ("a product's", land_descriptor_as(pb::Effect::Write, pb::Callers::Product)),
        ("a withheld one", descriptor_of("h.v1", &unstated)),
    ];
    let callers = || {
        [
            ("an agent through Agora", judged(Role::Agora), true),
            ("the owner", judged(Role::Other), false),
            ("a carried caller", carried(Some("node-b")), true),
        ]
    };
    let (mut refused, mut admitted) = (std::collections::BTreeSet::new(), 0);
    for (what, descriptor) in &descriptors {
        for far in [Far::Named(&[CARRIER, LAND]), Far::Named(&[CARRIER])] {
            let plane = ApiPlaneLayer::new(Reads::of(descriptor))
                .products(ProductCallers::of(descriptor, &[]).expect("no list"))
                .visible(Visible::of(descriptor, Arc::new(NoGrants)).expect("admitted"))
                .far(far);
            for (who, judged, stamped) in callers() {
                let direct = arrived(&plane, judged.clone(), stamped, LAND).await;
                let through = asked(&plane, judged, stamped).await;
                let held = |extensions: &http::Extensions| extensions.get::<HeldTo>().copied();
                let direct = direct.map(|request| held(request.extensions()));
                let through = through.map(|request| held(request.extensions()));
                assert_eq!(through, direct, "{what}, {who}");
                match direct {
                    Ok(held) => {
                        assert_eq!(held.map(|h| h.permission), Some(Permission::Ask), "{what}, {who}");
                        admitted += 1;
                    }
                    Err(said) => {
                        refused.insert(said.split(':').next().unwrap_or_default().to_owned());
                    }
                }
            }
        }
    }
    let refused: Vec<&str> = refused.iter().map(String::as_str).collect();
    assert_eq!(
        refused,
        [
            "carried-write-unbound",
            "far-caller-not-house",
            "jobs-unserved",
            "not-for-agent",
            "not-for-owner",
            "product-callers-unnamed"
        ],
        "every way these rows mean to keep one"
    );
    assert_eq!(admitted, 6, "the agent's to the agent and to the owner, the owner's to the owner, under each far rule");
}

/// Grants that deny [`LAND`] to one principal, and set nothing for anyone else.
struct Denies(Principal);

impl Grants for Denies {
    fn granted(&self, _: Party, principal: Option<&Principal>, _: &str) -> Granted {
        if principal == Some(&self.0) { Granted::Set(Permission::Deny) } else { Granted::Unset }
    }

    fn generation(&self) -> u64 {
        0
    }
}

/// J m/104702 [who-calls-goes-over-is-unproven]: who calls goes over with the carrier, so a principal whose grant denies
/// the method is denied it when it is asked about, never judged as nobody by the method's own default; and a bound this
/// plane sealed admits the method it decides, and is on the request answered. Red with the Caller left out of what goes
/// over (admitted), and with the CarriedBound left out (`carried-write-unbound`).
#[tokio::test]
async fn who_calls_goes_over_so_a_denied_principal_is_denied_and_a_bound_one_is_itself() {
    let set = land_descriptor_as(pb::Effect::Write, pb::Callers::Agent);
    let principal = || Principal::new("anemnez", "agent-a").expect("a principal");
    let visible = Visible::of(&set, Arc::new(Denies(principal()))).expect("admitted");
    let plane = ApiPlaneLayer::new(Reads::of(&set)).visible(visible);
    let mut carrier = arrived(&plane, judged(Role::Agora), true, CARRIER).await.expect("a read");
    let direct = AsDirect::of(&carrier).expect("admitted");
    let unproven = direct.judge(&carrier, LAND, Bytes::new()).expect("nobody denied");
    assert_eq!(unproven.extensions().get::<HeldTo>().map(|held| held.permission), Some(Permission::Ask));
    assert!(
        unproven.extensions().get::<crate::plane::ThroughAnother>().is_some(),
        "and it says it came through another"
    );
    let code = Ok(Code { identifier: "ai.anemnez.x".into(), team: "TEAM1".into() });
    let presented = Presented { token: Token::Verified(principal()), ..Presented::default() };
    let accept = Accept { role: Role::Agora, code: &code, carried: None };
    carrier.extensions_mut().insert(caller::judge(Some(accept), presented).expect("a caller"));
    let denied = direct.judge(&carrier, LAND, Bytes::new()).expect_err("denied by its grant");
    assert!(denied.message().starts_with("denied-by-grant"), "{}", denied.message());

    let decided = BoundDecided::of(&set, &[LAND]).expect("a method");
    let bound = decided.binder().bind("agent-a".into(), "node-b".into());
    let plane = ApiPlaneLayer::new(Reads::of(&set)).bound_decided(decided).far(Far::Named(&[CARRIER, LAND]));
    let mut carrier = arrived(&plane, carried(Some("node-b")), true, CARRIER).await.expect("a read");
    let direct = AsDirect::of(&carrier).expect("admitted");
    let unbound = direct.judge(&carrier, LAND, Bytes::new()).expect_err("unbound");
    assert!(unbound.message().starts_with("carried-write-unbound"), "{}", unbound.message());
    carrier.extensions_mut().insert(bound);
    let admitted = direct.judge(&carrier, LAND, Bytes::new()).expect("its product decides it");
    let held = admitted.extensions().get::<CarriedBound>().expect("the bound goes over");
    assert_eq!((held.principal.as_str(), held.via.as_str()), ("agent-a", "node-b"));
}

/// The request answered is the direct call's: its own resource, filled from its own message, and never what the
/// carrying call was found to carry, its claim, its resource or its wait; a message that doesn't fill the resource is
/// refused as the layer refuses one.
#[tokio::test]
async fn the_request_answered_carries_the_methods_own_resource_and_nothing_of_the_carriers() {
    let set = forge("{=host}/{owner}/{repo}");
    let resources = Resources::of(&set, host()).expect("handed");
    let plane = ApiPlaneLayer::new(Reads::of(&set)).over(&(ResourceLayer::new(resources), ReplyCapLayer::default()));
    let mut carrier = arrived(&plane, judged(Role::Agora), true, CARRIER).await.expect("a read");
    carrier.extensions_mut().insert(Resource("the carrier's".into()));
    carrier.extensions_mut().insert(Claimed { lane: "M".into(), via: "node-b".into() });
    let direct = AsDirect::of(&carrier).expect("admitted");
    let message = |owner: &str| framed(owner, "herald").slice(5..);

    let opened = direct.judge(&carrier, OPEN, message("anemnez")).expect("admitted");
    assert_eq!(resource_of(&opened), Some("github.com/anemnez/herald"));
    assert_eq!(opened.extensions().get::<Claimed>(), None, "the carrier's claim is its own");
    assert!(opened.metadata().get("grpc-timeout").is_none(), "and so is its wait");
    assert!(opened.metadata().get_bin(STAMP_METADATA_KEY).is_some(), "who calls goes over");
    assert_eq!(opened.extensions().get::<Judged>().map(|j| j.role), Some(Role::Agora));
    assert_eq!(opened.get_ref(), &message("anemnez"), "and the message is the method's");

    let named_none = direct.judge(&carrier, "/test.v1.Forge/List", message("anemnez")).expect("admitted");
    assert_eq!(resource_of(&named_none), None, "never the carrier's");
    let unread = direct.judge(&carrier, OPEN, message("../x")).expect_err("doesn't fill");
    assert_eq!(unread.code(), tonic::Code::InvalidArgument);
    assert!(unread.message().starts_with("resource-unread: "), "{}", unread.message());
}

/// A product's handler that asks about another method and answers what it heard, as its refusal's message.
fn asks(request: http::Request<BoxBody>) -> http::Response<BoxBody> {
    let parts = request.into_parts().0;
    let metadata = tonic::metadata::MetadataMap::from_headers(parts.headers);
    let carrier = tonic::Request::from_parts(metadata, parts.extensions, ());
    let direct = AsDirect::of(&carrier).expect("the served plane's");
    let opened = direct.judge(&carrier, OPEN, framed("anemnez", "herald").slice(5..)).expect("admitted");
    let past = direct.holds_reply(crate::reply_cap::tests::LAND, &reply(3));
    tonic::Status::aborted(format!("{:?} {:?}", resource_of(&opened), past.map_err(|status| status.code()))).into_http()
}

/// Through [`crate::serve::serve`]: the plane a product is served on hands its handlers what judges with that plane's
/// own resources and caps. Red with the layers under the plane left out of it.
#[tokio::test(flavor = "multi_thread")]
async fn a_served_planes_handler_asks_with_the_planes_own_resources_and_caps() {
    let heard = |descriptor: Vec<u8>| async move {
        let routes = crate::serve::ProductRoutes::new().add_service(Handler::new(asks)).expect("routes");
        let plane = crate::serve_fn_tests::plane_described(routes, descriptor).await;
        let mut grpc = tonic::client::Grpc::new(plane.channel.clone());
        grpc.ready().await.expect("ready");
        let codec = tonic::codec::ProstCodec::<pb::DescribeRequest, ()>::default();
        let path = http::uri::PathAndQuery::from_static("/rows.v1.Handler/Asks");
        let answer = grpc.unary(tonic::Request::new(pb::DescribeRequest::default()), path, codec).await;
        answer.expect_err("what it heard").message().to_owned()
    };
    assert_eq!(heard(forge("{owner}/{repo}")).await, "Some(\"anemnez/herald\") Ok(())");
    assert_eq!(heard(capped_descriptor(2)).await, "None Err(Internal)");
}

/// A path that is no gRPC path is the router's own answer, never a rule read by another path than the call's.
#[tokio::test]
async fn a_path_that_is_no_grpc_path_is_unimplemented() {
    let plane = ApiPlaneLayer::new(Reads::default());
    let carrier = arrived(&plane, judged(Role::Other), false, CARRIER).await.expect("a read");
    let direct = AsDirect::of(&carrier).expect("admitted");
    for path in ["", "Land", "/h.v1.H/Land?x", "/h.v1.H/Land#x", "http://x/h.v1.H/Land", "/h.v1.H/Land/x", "/h v1/Land"]
    {
        let refused = direct.judge(&carrier, path, Bytes::new()).expect_err(path);
        assert_eq!(refused.code(), tonic::Code::Unimplemented, "{path}");
    }
    let unjudged = AsDirect::of(&tonic::Request::new(())).expect_err("no plane admitted it");
    assert_eq!(unjudged.code(), tonic::Code::PermissionDenied);
}

/// A reply no layer counts is held to the caps its descriptor states, by the one name a served reply is.
#[tokio::test]
async fn a_reply_past_its_cap_is_refused_as_a_served_one_is() {
    let set = capped_descriptor(2);
    let caps = (ResourceLayer::default(), ReplyCapLayer::of(&set));
    let plane = ApiPlaneLayer::new(Reads::of(&set)).over(&caps);
    let carrier = arrived(&plane, judged(Role::Other), false, CARRIER).await.expect("a read");
    let direct = AsDirect::of(&carrier).expect("admitted");
    let land = crate::reply_cap::tests::LAND;
    assert!(direct.holds_reply(land, &reply(2)).is_ok());
    assert!(direct.holds_reply("/test.v1.H/Other", &reply(3)).is_ok(), "a method with no cap");
    let past = direct.holds_reply(land, &reply(3)).expect_err("past");
    assert_eq!(past.code(), tonic::Code::Internal);
    assert!(past.message().starts_with("reply-past-at-most: "), "{}", past.message());
}
