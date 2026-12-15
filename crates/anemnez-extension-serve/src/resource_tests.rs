//! The resource fill's rows (CONTRACT.md §1, resource_from; M m/93708): a call's resource is built from its own bytes
//! and the product's givens before any handler runs, handed to the handler, and a call that doesn't fill it never
//! reaches one.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use bytes::Bytes;
use http_body_util::BodyExt;
use prost::Message;
use tonic::body::BoxBody;
use tower_layer::Layer as _;
use tower_service::Service as _;

use super::{Resource, ResourceLayer, Resources};
use crate::pb;

fn ld(field: u32, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    prost::encoding::encode_key(field, prost::encoding::WireType::LengthDelimited, &mut out);
    prost::encoding::encode_varint(bytes.len() as u64, &mut out);
    out.extend_from_slice(bytes);
    out
}

const OPEN: &str = "/test.v1.Forge/Open";
const LIST: &str = "/test.v1.Forge/List";

/// A forge's descriptor: `Open` names its resource by `template` from `Req { owner = 1, repo = 2 }`; `List` names none.
fn forge(template: &str) -> Vec<u8> {
    use prost_types::field_descriptor_proto::{Label, Type};
    let field = |name: &str, number| prost_types::FieldDescriptorProto {
        name: Some(name.into()),
        number: Some(number),
        r#type: Some(Type::String as i32),
        label: Some(Label::Optional as i32),
        ..Default::default()
    };
    let mut named = crate::serve_tests::land_options(pb::Effect::Read, pb::Callers::Agent);
    (named.route, named.person_act, named.repeat) = (None, false, None);
    (named.target_from, named.settle) = (None, 0);
    named.examples.clear();
    named.resource_from = Some(pb::ResourceFrom { template: template.into() });
    let mut plain = named.clone();
    plain.resource_from = None;
    let method = |name: &str, options: &pb::MethodOptions| {
        let mut method = prost_types::MethodDescriptorProto {
            name: Some(name.into()),
            input_type: Some(".test.v1.Req".into()),
            output_type: Some(".test.v1.Req".into()),
            ..Default::default()
        }
        .encode_to_vec();
        method.extend(ld(4, &ld(51701, &options.encode_to_vec())));
        method
    };
    let mut service =
        prost_types::ServiceDescriptorProto { name: Some("Forge".into()), ..Default::default() }.encode_to_vec();
    service.extend(ld(2, &method("Open", &named)));
    service.extend(ld(2, &method("List", &plain)));
    let request = prost_types::DescriptorProto {
        name: Some("Req".into()),
        field: vec![field("owner", 1), field("repo", 2)],
        ..Default::default()
    };
    let mut file = prost_types::FileDescriptorProto {
        name: Some("forge.proto".into()),
        package: Some("test.v1".into()),
        message_type: vec![request],
        ..Default::default()
    }
    .encode_to_vec();
    file.extend(ld(6, &service));
    ld(1, &file)
}

/// A request's message, `owner` then `repo`, as one uncompressed gRPC frame.
fn framed(owner: &str, repo: &str) -> Bytes {
    let mut message = ld(1, owner.as_bytes());
    message.extend(ld(2, repo.as_bytes()));
    let mut out = vec![0];
    out.extend(u32::try_from(message.len()).expect("small").to_be_bytes());
    out.extend(message);
    Bytes::from(out)
}

/// What the handler kept of each call: its resource, and its body as it arrived.
type Kept = Arc<Mutex<Vec<(Option<String>, Bytes)>>>;

/// The product's handler: it keeps what each call carried and answers OK.
#[derive(Clone, Default)]
struct Handler(Kept);

impl tower_service::Service<http::Request<BoxBody>> for Handler {
    type Response = http::Response<BoxBody>;
    type Error = Infallible;
    type Future = std::pin::Pin<Box<dyn std::future::Future<Output = Result<Self::Response, Infallible>> + Send>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: http::Request<BoxBody>) -> Self::Future {
        let seen = Arc::clone(&self.0);
        Box::pin(async move {
            let (parts, body) = request.into_parts();
            let resource = parts.extensions.get::<Resource>().map(|r| r.0.clone());
            let body = body.collect().await.expect("read").to_bytes();
            seen.lock().expect("held").push((resource, body));
            Ok(tonic::Status::ok("").into_http())
        })
    }
}

fn host() -> BTreeMap<String, String> {
    BTreeMap::from([("host".to_owned(), "github.com".to_owned())])
}

/// A call to `path` with `body` through `layer` over `handler`: its grpc-status and message.
async fn call(layer: &ResourceLayer, handler: &Handler, path: &str, body: Bytes) -> (String, String) {
    let body = tonic::body::boxed(http_body_util::Full::new(body).map_err(|never| match never {}));
    let request = http::Request::builder().uri(path).body(body).expect("a request");
    let response = layer.layer(handler.clone()).call(request).await.expect("answered");
    let status = tonic::Status::from_header_map(response.headers()).expect("a status");
    (format!("{:?}", status.code()), status.message().to_owned())
}

/// a-resource-is-built-from-the-call: the handler gets the resource the face built from the call's own bytes and the
/// product's given, and the same body to decode; a method that names no resource passes untouched.
#[tokio::test]
async fn the_handler_gets_the_resource_the_face_built_from_the_call() {
    let layer = ResourceLayer::new(Resources::of(&forge("github:{=host}/{owner}/{repo}"), host()).expect("handed"));
    let handler = Handler::default();
    assert_eq!(call(&layer, &handler, OPEN, framed("anemnez", "iris")).await.0, "Ok");
    assert_eq!(call(&layer, &handler, LIST, framed("a/b", "")).await.0, "Ok", "List names none, so nothing is read");
    let seen = handler.0.lock().expect("held").clone();
    assert_eq!(
        seen,
        [(Some("github:github.com/anemnez/iris".to_owned()), framed("anemnez", "iris")), (None, framed("a/b", "")),]
    );
}

/// a-value-never-reaches-past-its-place: a call whose field would reach past its place, or whose bytes don't read, is
/// refused resource-unread naming the field, never its value, and never reaches the handler.
#[tokio::test]
async fn a_call_that_does_not_fill_its_resource_never_reaches_the_handler() {
    let layer = ResourceLayer::new(Resources::of(&forge("github:{=host}/{owner}/{repo}"), host()).expect("handed"));
    let handler = Handler::default();
    for (owner, repo, field) in [("anemnez", "", "repo"), ("anemnez", "x/../secret", "repo"), ("a:b", "iris", "owner")]
    {
        let (code, message) = call(&layer, &handler, OPEN, framed(owner, repo)).await;
        assert_eq!(code, "InvalidArgument", "{owner}/{repo}");
        assert!(message.starts_with("resource-unread: field ") && message.contains(field), "{message}");
        assert!(!message.contains("secret"), "the value is never said: {message}");
    }
    let compressed = {
        let mut bytes = framed("anemnez", "iris").to_vec();
        bytes[0] = 1;
        Bytes::from(bytes)
    };
    let (code, message) = call(&layer, &handler, OPEN, compressed).await;
    assert_eq!((code.as_str(), message.starts_with("resource-unread: the request")), ("InvalidArgument", true));
    assert!(handler.0.lock().expect("held").is_empty(), "no refused call reached the handler");
}

/// a-given-not-handed-is-refused-at-start: faces handed no `{=host}` are refused by name at the product's start; faces
/// built without handing it refuse each call to that method by the given's name, never fill a resource with a hole.
#[tokio::test]
async fn a_given_the_product_did_not_hand_refuses_the_start_by_name() {
    let descriptor = forge("github:{=host}/{owner}/{repo}");
    assert_eq!(Resources::of(&descriptor, BTreeMap::new()).expect_err("unhanded"), [format!("{OPEN}: {{=host}}")]);
    let (resources, unhanded) = Resources::unhanded(&descriptor);
    assert_eq!(unhanded, [format!("{OPEN}: {{=host}}")]);
    let handler = Handler::default();
    let (code, message) = call(&ResourceLayer::new(resources), &handler, OPEN, framed("anemnez", "iris")).await;
    // The product's fault, not the caller's (E's should the-products-fault-is-not-the-callers): no input of theirs helps.
    assert_eq!(code, "FailedPrecondition");
    assert!(message.contains("{=host}"), "{message}");
    assert!(handler.0.lock().expect("held").is_empty());
}

/// M's should an-unchecked-descriptor-names-no-resource-quietly, and E's must new-says-an-unchecked-descriptor: a
/// descriptor the contract's check refuses is refused here too, never read as one whose methods name no resource. Faces
/// built by `new` over it (the path most products take) serve every product call refused `descriptor-unchecked`,
/// FAILED_PRECONDITION, its handler never run, while the contract's own faces still answer; `try_new` refuses it at
/// build by that name. Red with the unchecked descriptor dropped by `unhanded`.
#[tokio::test]
async fn a_descriptor_the_check_refuses_is_refused_never_read_as_naming_none() {
    let bad: &[u8] = b"\xff\xff not a descriptor";
    let refused = Resources::of(bad, BTreeMap::new()).expect_err("fails closed");
    assert!(refused.iter().any(|why| why.starts_with("descriptor-unchecked: ")), "{refused:?}");
    let (resources, said) = Resources::unhanded(bad);
    assert_eq!(said, refused, "the faces' build says it");

    let layer = ResourceLayer::serving(resources);
    let handler = Handler::default();
    let (code, message) = call(&layer, &handler, LIST, framed("anemnez", "iris")).await;
    assert_eq!(code, "FailedPrecondition", "{message}");
    assert!(message.starts_with("descriptor-unchecked: "), "{message}");
    assert!(handler.0.lock().expect("held").is_empty(), "the handler never ran");
    let (code, _) = call(&layer, &handler, "/anemnez.extension.v1.Health/Check", framed("a", "b")).await;
    assert_eq!(code, "Ok", "the contract's own faces still answer");

    let manual = anemnez_clock::ManualClock::new();
    let journal = crate::Journal::new("forge/proof", 1, manual.clock());
    let events = crate::journal::EventsService::new(journal.clone(), crate::principal_tests::verifier(&manual, false));
    let built = crate::ApiFaces::try_new(crate::Describe::new(bad.to_vec()), crate::Board::new(journal), events);
    assert_eq!(built.map(|_| ()).expect_err("refused at build").0, anemnez_extension::peer::DESCRIPTOR_UNCHECKED);
}

/// M's choice on a-given-not-handed-is-refused-at-start: `try_new` refuses faces whose template reads a given at
/// build, by name; `new` builds them, and `resources_given` hands it. Faces whose templates read none pass `try_new`.
#[test]
fn try_new_refuses_a_given_unhanded_at_build() {
    let faces = |template: &str, strict: bool| {
        let manual = anemnez_clock::ManualClock::new();
        let journal = crate::Journal::new("forge/proof", 1, manual.clock());
        let events =
            crate::journal::EventsService::new(journal.clone(), crate::principal_tests::verifier(&manual, false));
        let describe = crate::Describe::new(forge(template));
        if strict {
            crate::ApiFaces::try_new(describe, crate::Board::new(journal), events).map(|_| ())
        } else {
            crate::ApiFaces::new(describe, crate::Board::new(journal), events).resources_given(host()).map(|_| ())
        }
    };
    let refused = faces("github:{=host}/{owner}/{repo}", true).expect_err("unhanded at build");
    assert_eq!(refused.0, crate::serve::RESOURCE_GIVEN_UNHANDED);
    assert!(refused.1.contains(&format!("{OPEN}: {{=host}}")), "{}", refused.1);
    assert!(faces("github:{=host}/{owner}/{repo}", false).is_ok(), "new, then the given handed");
    assert!(faces("github:host/{owner}/{repo}", true).is_ok(), "no given read");
}
