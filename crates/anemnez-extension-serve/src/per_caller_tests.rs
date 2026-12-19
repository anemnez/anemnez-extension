//! What each caller is shown and what it is admitted on the API plane, from one judgment (CONTRACT.md
//! `shown-is-the-admission`; ergon:M/faces-visible-per-caller head 2, D m/90681).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use anemnez_clock::ManualClock;
use anemnez_extension::caller::Principal;
use anemnez_extension::health::State;
use anemnez_extension::mcp::STAMP_METADATA_KEY;
use anemnez_extension::options::Permission;
use anemnez_extension::peer::Role;
use anemnez_extension::visible::{GRANTS_UNREAD, Granted, Grants, NOT_FOR_AGENT, NoGrants, Party};
use tonic::body::BoxBody;

use super::{HIDDEN_METADATA_KEY, HeldTo, Visible, party};
use crate::journal::{EventsService, Journal};
use crate::plane::{ApiPlaneLayer, PLANE_REFUSALS, Reads};
use crate::serve::{ApiFaces, ProductRoutes, Stop, serve};
use crate::serve_tests::{descriptor_of, land_descriptor_as, land_options};
use crate::{Accepted, Board, Describe, Judged, pb};

/// The one offered method of the rows' descriptors.
const LAND: &str = "/h.v1.H/Land";

/// Land, which only the product's owner calls (ASK, a person's act).
fn owners_land() -> Vec<u8> {
    land_descriptor_as(pb::Effect::Write, pb::Callers::Owner)
}

/// Land as an agent's read whose own default is ALLOW.
fn agents_allowed_land() -> Vec<u8> {
    let mut options = land_options(pb::Effect::Read, pb::Callers::Agent);
    options.permission = pb::Permission::Allow as i32;
    options.person_act = false;
    options.presence = pb::Presence::Full as i32;
    descriptor_of("h.v1", &options)
}

/// Grants as a store keeps them: a generation it moves, and whether it could be read.
#[derive(Default)]
struct Store {
    generation: AtomicU64,
    unread: bool,
}

impl Grants for Store {
    fn granted(&self, _: Party, _: Option<&Principal>, _: &str) -> Granted {
        if self.unread { Granted::Unread } else { Granted::Unset }
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }
}

/// A Describe call from a connection judged `role`, stamped (an agent's, through Agora) or not, asking for hidden
/// entries or not: the reply, answered by the service itself.
async fn described(describe: &Describe, role: Role, stamped: bool, hidden_too: bool) -> pb::DescribeReply {
    use pb::describe_server::Describe as _;
    let mut request = tonic::Request::new(pb::DescribeRequest::default());
    request.extensions_mut().insert(crate::plane_tests::judged(role));
    if stamped {
        request.metadata_mut().insert_bin(STAMP_METADATA_KEY, tonic::metadata::MetadataValue::from_bytes(b"stamp"));
    }
    if hidden_too {
        request.metadata_mut().insert(HIDDEN_METADATA_KEY, tonic::metadata::MetadataValue::from_static("1"));
    }
    describe.get(request).await.expect("Describe answers").into_inner()
}

/// Each entry as (path, shown, why).
fn seen(reply: &pb::DescribeReply) -> Vec<(String, bool, String)> {
    reply
        .shown
        .iter()
        .map(|m| (m.path.clone(), matches!(m.seen, Some(pb::method_shown::Seen::Shown(_))), m.why.clone()))
        .collect()
}

/// A call to Land from `role`, stamped or not, through a plane whose reads are `descriptor`'s, judging by `visible`: the
/// refusal's message, if it was refused, and what the product's service was handed, if it ran.
async fn called(
    descriptor: &[u8],
    visible: Visible,
    role: Role,
    stamped: bool,
) -> (Option<String>, Option<Option<HeldTo>>) {
    use tower_layer::Layer as _;
    use tower_service::Service as _;
    let kept = Arc::new(std::sync::Mutex::new(None));
    let keeping = Arc::clone(&kept);
    let keeps = crate::plane_tests::Handler::new(move |request| {
        *keeping.lock().expect("kept") = Some(request.extensions().get::<HeldTo>().copied());
        http::Response::new(tonic::body::empty_body())
    });
    // The plane names its far rule, admitting the one method these rows call, so a carried call reaches the rules
    // they judge (since NO_FAR_RULE_ENFORCED, a plane naming none refuses it first).
    let mut service =
        ApiPlaneLayer::new(Reads::of(descriptor)).visible(visible).far(crate::plane::Far::Named(&[LAND])).layer(keeps);
    let mut request = http::Request::builder()
        .uri(LAND)
        .header("content-type", "application/grpc")
        .body(tonic::body::empty_body())
        .expect("a request");
    if stamped {
        let mut metadata = tonic::metadata::MetadataMap::new();
        metadata.insert_bin(STAMP_METADATA_KEY, tonic::metadata::MetadataValue::from_bytes(b"stamp"));
        request.headers_mut().extend(metadata.into_headers());
    }
    request.extensions_mut().insert::<Judged>(crate::plane_tests::judged(role));
    let response = service.call(request).await.expect("answered");
    let said = tonic::Status::from_header_map(response.headers()).map(|s| s.message().to_owned());
    let ran = kept.lock().expect("kept").take();
    (said, ran)
}

/// A product's own `h.v1.H` service, answering as an error's message what the plane held its call to.
#[derive(Clone)]
struct Lander;

impl tonic::server::NamedService for Lander {
    const NAME: &'static str = "h.v1.H";
}

impl tower_service::Service<http::Request<BoxBody>> for Lander {
    type Response = http::Response<BoxBody>;
    type Error = std::convert::Infallible;
    type Future = std::future::Ready<Result<http::Response<BoxBody>, std::convert::Infallible>>;
    fn poll_ready(&mut self, _: &mut std::task::Context<'_>) -> std::task::Poll<Result<(), Self::Error>> {
        std::task::Poll::Ready(Ok(()))
    }
    fn call(&mut self, request: http::Request<BoxBody>) -> Self::Future {
        let held = request.extensions().get::<HeldTo>().copied();
        std::future::ready(Ok(tonic::Status::unavailable(format!("product: {held:?}")).into_http()))
    }
}

/// D m/90681 [shown-is-the-admission], through the one serving function: a per-caller product's Describe hides the
/// owner-only Land from an agent (Agora's stamped call) and says why when asked, and Land named anyway is refused by
/// the plane with that why, word for word, before the product's service runs. The owner (a local unstamped peer) is
/// shown it and its call reaches the service held to its ASK. Red with the plane admitting past the judgment.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_naming_the_owner_only_method_is_refused_with_the_why_describe_hides_it_with() {
    for (role, stamped) in [(Role::Agora, true), (Role::Other, false)] {
        let manual = ManualClock::new();
        let journal = Journal::new("a1b2c3d4.boot1", 8, manual.clock());
        let board = Board::new(journal.clone());
        board.set(State::Serving, "all well");
        let events = EventsService::new(journal, crate::principal_tests::verifier(&manual, false));
        let describe = Describe::new(owners_land()).per_caller(Arc::new(NoGrants)).expect("admitted");
        let faces = ApiFaces::new(describe, board, events);
        let (_dir, socket, incoming) =
            crate::serve_tests::listen_as(move |io| Accepted::new(io, crate::serve_fn_tests::peer(role), role));
        let routes = ProductRoutes::new().add_service(Lander).expect("the product's own service");
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let signal = async move {
            drop(stopped.await);
        };
        let stop_on = Stop { signal, within: std::time::Duration::from_secs(30), clock: manual.clock() };
        let server = tokio::spawn(serve(faces, routes, &[], incoming, stop_on));
        let channel = crate::serve_tests::channel_to(socket).await;

        let stamp = |request: &mut tonic::Request<pb::DescribeRequest>| {
            if stamped {
                let bytes = tonic::metadata::MetadataValue::from_bytes(b"stamp");
                request.metadata_mut().insert_bin(STAMP_METADATA_KEY, bytes);
            }
        };
        let mut ask = tonic::Request::new(pb::DescribeRequest::default());
        stamp(&mut ask);
        ask.metadata_mut().insert(HIDDEN_METADATA_KEY, tonic::metadata::MetadataValue::from_static("1"));
        let mut describe = pb::describe_client::DescribeClient::new(channel.clone());
        let reply = describe.get(ask).await.expect("Describe answers").into_inner();

        let mut grpc = tonic::client::Grpc::new(channel.clone());
        grpc.ready().await.expect("ready");
        let codec = tonic::codec::ProstCodec::<pb::DescribeRequest, pb::DescribeReply>::default();
        let mut call = tonic::Request::new(pb::DescribeRequest::default());
        stamp(&mut call);
        let status = grpc
            .unary(call, http::uri::PathAndQuery::from_static(LAND), codec)
            .await
            .expect_err("the row's service answers every call with a status");

        if role == Role::Agora {
            assert_eq!(seen(&reply), [(LAND.to_owned(), false, NOT_FOR_AGENT.to_owned())], "hidden, and why");
            assert_eq!(status.code(), tonic::Code::PermissionDenied, "refused before the service: {status:?}");
            let name = status.message().split_once(": ").map_or(status.message(), |(name, _)| name);
            assert_eq!(name, reply.shown[0].why, "the refusal's why is the why Describe hides it with");
        } else {
            assert_eq!(seen(&reply), [(LAND.to_owned(), true, String::new())], "the owner is shown it");
            let held = HeldTo { party: Party::Owner, permission: Permission::Ask, why: "" };
            assert_eq!(status.message(), format!("product: {:?}", Some(held)), "admitted, held to its ASK");
        }
        drop(stop);
        server.abort();
    }
}

/// D's should [a-hidden-verb-says-whose-it-is]: Describe lists only what the caller is shown by default, a generation
/// beside it saying an empty list is "shown nothing", never "not per caller"; asked with the hidden metadata, every
/// offered method, the hidden one with its why. Red with the hidden metadata unread.
#[tokio::test]
async fn hidden_entries_are_read_on_request_and_the_default_is_shown_only() {
    let describe = Describe::new(owners_land()).per_caller(Arc::new(NoGrants)).expect("admitted");
    let plain = described(&describe, Role::Agora, true, false).await;
    assert_eq!((plain.shown.len(), plain.grants_generation), (0, Some(0)), "shown nothing, said so");
    let asked = described(&describe, Role::Agora, true, true).await;
    assert_eq!(seen(&asked), [(LAND.to_owned(), false, NOT_FOR_AGENT.to_owned())]);
    let fabricd = described(&describe, Role::Fabricd, false, true).await;
    assert_eq!((fabricd.shown.len(), fabricd.grants_generation), (0, None), "fabricd is judged by nothing");
    let alike = described(&Describe::new(owners_land()), Role::Agora, true, true).await;
    assert_eq!((alike.shown.len(), alike.grants_generation), (0, None), "a product not per caller answers all alike");
}

/// D m/90681 [a-change-is-told]: Describe says the generation of the grants it read, so a face tells its caller when
/// it moved; grants that never change say 0 for good. Red with the generation left unsaid.
#[tokio::test]
async fn describe_says_the_grants_generation_it_read() {
    let store = Arc::new(Store { generation: AtomicU64::new(3), unread: false });
    let describe = Describe::new(agents_allowed_land()).per_caller(Arc::clone(&store) as Arc<dyn Grants>);
    let describe = describe.expect("admitted");
    assert_eq!(described(&describe, Role::Agora, true, false).await.grants_generation, Some(3));
    store.generation.store(4, Ordering::SeqCst);
    assert_eq!(described(&describe, Role::Agora, true, false).await.grants_generation, Some(4), "moved, and told");
    let none = Describe::new(agents_allowed_land()).per_caller(Arc::new(NoGrants)).expect("admitted");
    for _ in 0..2 {
        assert_eq!(described(&none, Role::Agora, true, false).await.grants_generation, Some(0), "never moves");
    }
}

/// D m/90681 [unread-grants-hide-nothing-silently]: a grants store that couldn't be read is never "no grants". An
/// agent's ALLOW read shows as ASK, its why grants-unread, on Describe; and a call to it is admitted held to the same
/// ASK and why. Red with Unread read as Unset.
#[tokio::test]
async fn unread_grants_show_and_admit_ask_at_most_saying_grants_unread() {
    let grants: Arc<dyn Grants> = Arc::new(Store { generation: AtomicU64::new(0), unread: true });
    let describe = Describe::new(agents_allowed_land()).per_caller(Arc::clone(&grants)).expect("admitted");
    let reply = described(&describe, Role::Agora, true, false).await;
    assert_eq!(seen(&reply), [(LAND.to_owned(), true, GRANTS_UNREAD.to_owned())]);
    let shown = pb::Shown { presence: pb::Presence::Full as i32, permission: pb::Permission::Ask as i32 };
    assert_eq!(reply.shown[0].seen, Some(pb::method_shown::Seen::Shown(shown)), "ASK at most");

    let visible = describe.visible().expect("per caller").clone();
    let held = HeldTo { party: Party::Agent, permission: Permission::Ask, why: GRANTS_UNREAD };
    assert_eq!(
        called(&agents_allowed_land(), visible, Role::Agora, true).await,
        (None, Some(Some(held))),
        "admitted the same, said the same"
    );

    let read = Visible::of(&agents_allowed_land(), Arc::new(NoGrants)).expect("admitted");
    let allowed = HeldTo { party: Party::Agent, permission: Permission::Allow, why: "" };
    assert_eq!(
        called(&agents_allowed_land(), read, Role::Agora, true).await,
        (None, Some(Some(allowed))),
        "read grants keep the ALLOW"
    );
}

/// The plane refuses a hidden method with the why it is hidden with, through the layer itself: a carried read the
/// owner alone calls is an agent's, refused with the kernel's name in the house form, after the plane's own rules
/// (fabricd's first); and every why the kernel hides with is a plane refusal that says its fix.
#[tokio::test]
async fn the_plane_refuses_a_hidden_method_by_the_kernels_why() {
    let owners_read = land_descriptor_as(pb::Effect::Read, pb::Callers::Owner);
    let visible = Visible::of(&owners_read, Arc::new(NoGrants)).expect("admitted");
    let (said, ran) = called(&owners_read, visible.clone(), Role::Carried, false).await;
    assert_eq!(said.as_deref(), Some(crate::plane::said(NOT_FOR_AGENT).as_str()), "a carried call is an agent's");
    assert_eq!(ran, None, "the service never ran");
    let (said, ran) = called(&owners_read, visible, Role::Fabricd, false).await;
    assert!(said.is_some_and(|s| s.starts_with("fabricd-reads-describe-only")), "fabricd's own rule, first");
    assert_eq!(ran, None);
    for why in anemnez_extension::visible::HIDDEN_WHYS {
        assert!(PLANE_REFUSALS.contains(&why), "{why} is a plane refusal");
        assert!(crate::plane::said(why).len() > why.len() + 2, "{why} says its fix");
    }
}

/// J m/104623 withheld-is-still-refused: a method its product declares and doesn't offer, for a flag its own service
/// doesn't state, is refused by that flag's name, whoever calls, per caller or not, and never reaches the service,
/// which would run it with no HeldTo, no Resource and no cap. Stated, the same call is judged as any. SEEN RED on
/// 54e14681 (Land ran unjudged) and with each flag's name left out of the plane's list.
#[tokio::test]
async fn a_method_withheld_for_an_unstated_flag_is_refused_by_the_flags_name_and_never_served() {
    for flag in anemnez_extension::options::STATED_BY_FLAGS {
        let options =
            pb::MethodOptions { stated_by: vec![flag.into()], ..land_options(pb::Effect::Write, pb::Callers::Owner) };
        let name = flag.replace("_served", "-unserved");
        let withheld = descriptor_of("h.v1", &options);
        let visible = Visible::of(&withheld, Arc::new(NoGrants)).expect("admitted");
        for (role, stamped) in [(Role::Agora, true), (Role::Other, false), (Role::Carried, true)] {
            let (said, ran) = called(&withheld, visible.clone(), role, stamped).await;
            let said = said.expect("refused");
            assert!(said.starts_with(&format!("{name}: ")), "{flag}, {role:?}: {said}");
            assert!(said.contains(&format!("states `{flag}: true`")), "its fix: {said}");
            assert_eq!(ran, None, "{flag}, {role:?}: the service never ran");
        }
        assert!(PLANE_REFUSALS.contains(&name.as_str()), "{name} is a plane refusal");
    }
    let product = pb::ServiceOptions {
        contract: "h".into(),
        version: "1.0.0".into(),
        cursor_scope: pb::CursorScope::Swarm as i32,
        jobs_served: true,
        ..Default::default()
    };
    let options = pb::MethodOptions {
        stated_by: vec!["jobs_served".into()],
        ..land_options(pb::Effect::Write, pb::Callers::Owner)
    };
    let stated = crate::serve_tests::descriptor_with("h.v1", &options, Some(&product));
    let visible = Visible::of(&stated, Arc::new(NoGrants)).expect("admitted");
    let (said, _) = called(&stated, visible.clone(), Role::Agora, true).await;
    assert_eq!(said.as_deref(), Some(crate::plane::said(NOT_FOR_AGENT).as_str()), "offered, so judged as any");
    let (said, ran) = called(&stated, visible, Role::Other, false).await;
    assert_eq!((said, ran.flatten().map(|held| held.permission)), (None, Some(Permission::Ask)), "its owner's, held");
}

/// D m/105168, claim `one-orient`: a shared contract's orient that yields to the product's own is refused as any withheld
/// method is, by a name of its own whose fix is the caller's, never as a flag to state. SEEN RED with it left to the
/// unknown flag's refusal.
#[test]
fn an_orient_that_yields_is_refused_by_its_own_name() {
    let refusal = crate::plane::PlaneRefusal::unstated(anemnez_extension::options::ORIENT_YIELDS);
    assert_eq!(refusal.name(), anemnez_extension::peer::ORIENT_YIELDS_TO_OWN);
    assert_eq!(refusal.whose(), anemnez_extension::teaching::Whose::Caller);
    assert!(refusal.why().is_some_and(|why| why.contains("call the orient its Describe lists")));
    assert!(PLANE_REFUSALS.contains(&refusal.name()));
}

/// How a call arrived is one party, read by one function for the plane and Describe alike (D m/90681).
#[test]
fn each_arrival_is_one_party() {
    let rows = [
        (Some(Role::Agora), true, false, Some(Party::Agent)),
        (Some(Role::Carried), false, false, Some(Party::Agent)),
        (Some(Role::Carried), true, false, Some(Party::Agent)),
        (Some(Role::Other), false, false, Some(Party::Owner)),
        (Some(Role::Agora), false, false, Some(Party::Owner)),
        (Some(Role::Other), false, true, Some(Party::Product)),
        (Some(Role::Carried), false, true, Some(Party::Product)),
        (Some(Role::Fabricd), false, false, None),
        (Some(Role::HouseReader), false, false, None),
        (None, false, false, None),
    ];
    for (role, stamped, product, said) in rows {
        assert_eq!(party(role, stamped, product), said, "{role:?} stamped {stamped} product {product}");
    }
}

/// A per-caller Describe needs an admitted descriptor (D m/15110): one `check_descriptor` refuses is refused at
/// construction with its refusals, never answered as if it offered nothing.
#[test]
fn a_per_caller_describe_of_a_descriptor_not_admitted_is_refused() {
    let refused = Describe::new(vec![0xff, 0xff, 0xff]).per_caller(Arc::new(NoGrants));
    assert!(refused.is_err_and(|refusals| !refusals.is_empty()), "refused with its reasons");
}
