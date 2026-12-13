//! The reply cap's rows (ergon:M/forge-open-reply-said, J m/88829, E m/88894's second condition): a reply past the cap
//! its descriptor states is held back by name, never cut; within it, or already an error, it passes as sent.

use std::convert::Infallible;
use std::task::{Context, Poll};

use bytes::Bytes;
use http_body_util::BodyExt;
use prost::Message;
use tonic::body::BoxBody;
use tower_layer::Layer as _;
use tower_service::Service as _;

use super::{REPLY_PAST_AT_MOST, ReplyCapLayer};
use crate::pb;

/// One length-delimited record of field `field`.
fn ld(field: u32, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    prost::encoding::encode_key(field, prost::encoding::WireType::LengthDelimited, &mut out);
    prost::encoding::encode_varint(bytes.len() as u64, &mut out);
    out.extend_from_slice(bytes);
    out
}

/// A product's descriptor: service `test.v1.H`, method `Land` answering one `Reply` whose `said` (field 2, strings)
/// states `at_most`, beside a `note` (field 1) no cap names.
pub(crate) fn capped_descriptor(at_most: u8) -> Vec<u8> {
    use prost_types::field_descriptor_proto::{Label, Type};
    let mut options = crate::serve_tests::land_options(pb::Effect::Write, pb::Callers::Agent);
    options.result = Some(pb::Result { shape: Some(pb::result::Shape::One(pb::result::One {})) });
    options.examples.clear();
    let field = |name: &str, number, label: Label| prost_types::FieldDescriptorProto {
        name: Some(name.into()),
        number: Some(number),
        r#type: Some(Type::String as i32),
        label: Some(label as i32),
        ..Default::default()
    };
    let mut said = field("said", 2, Label::Repeated).encode_to_vec();
    said.extend(ld(8, &ld(51703, &[0x18, at_most])));
    let mut reply = prost_types::DescriptorProto { name: Some("Reply".into()), ..Default::default() }.encode_to_vec();
    reply.extend(ld(2, &field("note", 1, Label::Optional).encode_to_vec()));
    reply.extend(ld(2, &said));
    let request = prost_types::DescriptorProto {
        name: Some("Req".into()),
        field: vec![field("train", 1, Label::Optional)],
        ..Default::default()
    };
    let mut method = prost_types::MethodDescriptorProto {
        name: Some("Land".into()),
        input_type: Some(".test.v1.Req".into()),
        output_type: Some(".test.v1.Reply".into()),
        ..Default::default()
    }
    .encode_to_vec();
    method.extend(ld(4, &ld(51701, &options.encode_to_vec())));
    let mut service =
        prost_types::ServiceDescriptorProto { name: Some("H".into()), ..Default::default() }.encode_to_vec();
    service.extend(ld(2, &method));
    let mut file = prost_types::FileDescriptorProto {
        name: Some("h.proto".into()),
        package: Some("test.v1".into()),
        message_type: vec![request],
        ..Default::default()
    }
    .encode_to_vec();
    file.extend(ld(4, &reply));
    file.extend(ld(6, &service));
    ld(1, &file)
}

pub(crate) const LAND: &str = "/test.v1.H/Land";

/// [`Says`]'s count for a reply whose bytes don't read.
const CUT: usize = usize::MAX;

/// [`Says`]'s count for a reply of 3 whose frame says it is compressed: one the layer can't count.
const COMPRESSED: usize = usize::MAX - 1;

/// A reply's message: a note and `said` strings.
pub(crate) fn reply(said: usize) -> Vec<u8> {
    let mut message = ld(1, b"landed");
    for i in 0..said {
        message.extend(ld(2, format!("field-{i}").as_bytes()));
    }
    message
}

/// A product's own service, `test.v1.H`, answering each call OK with [`reply`] of `N` said, as tonic sends one: a
/// frame, then `grpc-status: 0` in the trailers.
#[derive(Clone)]
pub(crate) struct Says<const N: usize>;

impl<const N: usize> tonic::server::NamedService for Says<N> {
    const NAME: &'static str = "test.v1.H";
}

impl<const N: usize> tower_service::Service<http::Request<BoxBody>> for Says<N> {
    type Response = http::Response<BoxBody>;
    type Error = Infallible;
    type Future = std::future::Ready<Result<http::Response<BoxBody>, Infallible>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, _request: http::Request<BoxBody>) -> Self::Future {
        // `CUT` sends a record cut short: bytes that don't read as the wire.
        let message = if N == CUT { vec![0x12, 0x05, b'x'] } else { reply(N.min(3)) };
        let mut framed = vec![u8::from(N == COMPRESSED)];
        framed.extend(u32::try_from(message.len()).expect("small").to_be_bytes());
        framed.extend(message);
        let mut trailers = http::HeaderMap::new();
        trailers.insert("grpc-status", http::HeaderValue::from_static("0"));
        let frames = [http_body::Frame::data(Bytes::from(framed)), http_body::Frame::trailers(trailers)];
        let stream = futures_util::stream::iter(frames.into_iter().map(Ok::<_, Infallible>));
        let body = tonic::body::boxed(http_body_util::StreamBody::new(stream).map_err(|never| match never {}));
        let response = http::Response::builder().header("content-type", "application/grpc").body(body);
        std::future::ready(Ok(response.expect("a response")))
    }
}

/// A call to `path` through the layer over [`Says<N>`]: the response's grpc-status (header or trailer), its message
/// when it has one, and its body's data.
async fn through<const N: usize>(layer: &ReplyCapLayer, path: &str) -> (String, String, Bytes) {
    let request = http::Request::builder().uri(path).body(tonic::body::empty_body()).expect("a request");
    let response = layer.layer(Says::<N>).call(request).await.expect("answered");
    let (parts, body) = response.into_parts();
    let collected = body.collect().await.expect("read");
    let read = |name| {
        let header = parts.headers.get(name).or_else(|| collected.trailers().and_then(|t| t.get(name)));
        header.and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned()
    };
    let message = tonic::Status::from_header_map(&parts.headers).map(|s| s.message().to_owned()).unwrap_or_default();
    (read("grpc-status"), message, collected.to_bytes())
}

/// The descriptor's cap is read by method, and a reply within it passes as it was sent, its trailers kept; past it, it
/// is held back as INTERNAL `reply-past-at-most`, naming the field, never cut to fit, and so is one whose bytes can't
/// be counted, its bytes or its frame (E m/90146). A method whose reply states no cap isn't read. Red with the layer
/// reading no caps, with a past reply passed on, with an uncounted one passed as within, and with a compressed frame
/// passed as sent.
#[tokio::test]
async fn a_reply_past_its_cap_is_held_back_by_name() {
    let layer = ReplyCapLayer::of(&capped_descriptor(2));
    let (status, _, body) = through::<2>(&layer, LAND).await;
    assert_eq!(status, "0", "within its cap");
    assert_eq!(&body[5..], reply(2).as_slice(), "as it was sent");
    let (status, message, body) = through::<3>(&layer, LAND).await;
    assert_eq!(status, (tonic::Code::Internal as i32).to_string(), "{message}");
    assert!(message.starts_with(REPLY_PAST_AT_MOST) && message.contains("`said` holds 3, past the 2"), "{message}");
    assert!(body.is_empty(), "never cut to fit: nothing of the reply is sent");
    let (status, message, _) = through::<CUT>(&layer, LAND).await;
    assert_eq!(status, (tonic::Code::Internal as i32).to_string(), "{message}");
    assert!(message.starts_with(REPLY_PAST_AT_MOST) && message.contains("don't read"), "uncounted, never within");
    let (status, message, _) = through::<COMPRESSED>(&layer, LAND).await;
    assert_eq!(status, (tonic::Code::Internal as i32).to_string(), "a compressed frame: {message}");
    assert!(message.contains("isn't one uncompressed frame"), "{message}");
    let (status, _, _) = through::<3>(&layer, "/test.v1.H/Other").await;
    assert_eq!(status, "0", "a method that states no cap passes untouched");
}

/// A reply that is already an error is the handler's own, and passes as it is.
#[tokio::test]
async fn an_error_reply_passes_as_it_is() {
    let layer = ReplyCapLayer::of(&capped_descriptor(2));
    let request = http::Request::builder().uri(LAND).body(tonic::body::empty_body()).expect("a request");
    let refused = tower::service_fn(|_: http::Request<BoxBody>| async {
        Ok::<_, Infallible>(tonic::Status::not_found("no train").into_http())
    });
    let response = layer.layer(refused).call(request).await.expect("answered");
    assert_eq!(response.headers().get("grpc-status").map(http::HeaderValue::as_bytes), Some(&b"5"[..]));
}

/// Through [`crate::serve::serve`]: a product's reply past the cap its own descriptor states reaches the caller as
/// `reply-past-at-most`, and one within it as sent. Red with the layer left off the plane.
#[tokio::test(flavor = "multi_thread")]
async fn serve_holds_a_products_reply_to_its_cap() {
    use crate::serve::ProductRoutes;
    async fn land(routes: ProductRoutes) -> Result<(), (tonic::Code, String)> {
        let plane = crate::serve_fn_tests::plane_described(routes, capped_descriptor(2)).await;
        let mut grpc = tonic::client::Grpc::new(plane.channel.clone());
        grpc.ready().await.expect("ready");
        let codec = tonic::codec::ProstCodec::<pb::DescribeRequest, ()>::default();
        let path = http::uri::PathAndQuery::from_static(LAND);
        let answer = grpc.unary(tonic::Request::new(pb::DescribeRequest::default()), path, codec).await;
        answer.map(drop).map_err(|status| (status.code(), status.message().to_owned()))
    }
    assert_eq!(land(ProductRoutes::new().add_service(Says::<2>).expect("routes")).await, Ok(()));
    let past = land(ProductRoutes::new().add_service(Says::<3>).expect("routes")).await;
    assert!(
        matches!(&past, Err((tonic::Code::Internal, message)) if message.starts_with(REPLY_PAST_AT_MOST)),
        "{past:?}"
    );
}
