//! The serving face's claims, each on a `ManualClock` so no test waits time out for real.
//! Claim names are substrate `docs/plans/ASYNCIFICATION.md`'s (`async-…`) and CONTRACT.md's.

use std::time::Duration;

use anemnez_clock::{ManualClock, Mono};
use prost::Message;

use crate::journal::{Journal, Refusal};
use crate::{Board, Describe, pb};
use anemnez_extension::health::State;

const ORIGIN: &str = "a1b2c3d4.boot1";
/// The real-time bound on waiting for a spawned reader to park on the clock.
const PARK: Duration = Duration::from_secs(30);

pub(crate) fn journal(kept: usize) -> (Journal, ManualClock) {
    let manual = ManualClock::new();
    (Journal::new(ORIGIN, kept, manual.clock()), manual)
}

fn far(manual: &ManualClock) -> Mono {
    manual.now() + Duration::from_secs(3600)
}

fn kinds(list: &[&str]) -> Vec<String> {
    list.iter().map(|k| (*k).to_owned()).collect()
}

/// async-stream-never-awaits-a-subscriber: publishing is a plain call that a subscriber which never
/// reads cannot hold up; once it has fallen further behind than the journal keeps, its stream ends
/// with data-loss, never silently.
#[tokio::test]
async fn a_publisher_never_waits_on_a_subscriber_that_never_reads() {
    let (journal, manual) = journal(4);
    let mut idle = journal.subscribe("", Vec::new(), far(&manual)).expect("subscribes");
    for i in 0..100u8 {
        journal.publish("tick", vec![i]);
    }
    assert_eq!(idle.next().await, Some(Err(Refusal::DataLoss)));
    assert_eq!(idle.next().await, None, "the stream ends after data-loss");

    // A subscriber that keeps up loses nothing.
    let mut live = journal.subscribe(&journal.head(), Vec::new(), far(&manual)).expect("subscribes");
    let cursor = journal.publish("tick", vec![100]);
    let event = live.next().await.expect("an event").expect("not refused");
    assert_eq!((event.cursor, event.payload), (cursor, vec![100]));
}

/// CONTRACT.md: a stream ends with `expired` at its principal token's expiry, a deadline on the
/// injected clock, and not a moment before.
#[tokio::test]
async fn a_stream_ends_with_expired_at_its_tokens_expiry_on_the_injected_clock() {
    let (journal, manual) = journal(8);
    let expires = manual.now() + Duration::from_secs(60);
    let mut sub = journal.subscribe("", Vec::new(), expires).expect("subscribes");
    let reader = tokio::spawn(async move { sub.next().await });
    assert!(manual.until_waiting(1, PARK).await, "the reader parks on its expiry");

    manual.advance(Duration::from_secs(59)).await;
    manual.settle().await;
    assert!(!reader.is_finished(), "a second before its expiry the stream is open");

    manual.advance(Duration::from_secs(1)).await;
    assert_eq!(reader.await.expect("joins"), Some(Err(Refusal::Expired)));

    // A stream opened past its expiry ends at once.
    let mut late = journal.subscribe("", Vec::new(), manual.now()).expect("subscribes");
    assert_eq!(late.next().await, Some(Err(Refusal::Expired)));
}

/// async-cancelled-only-by-its-owner: dropping a subscriber mid-wait (a disconnected client's
/// handler future) cancels nothing else: the journal keeps publishing and every other subscriber
/// keeps reading.
#[tokio::test]
async fn a_dropped_subscriber_cancels_nothing() {
    let (journal, manual) = journal(8);
    let mut kept = journal.subscribe("", Vec::new(), far(&manual)).expect("subscribes");
    let mut gone = journal.subscribe("", Vec::new(), far(&manual)).expect("subscribes");
    let staying = tokio::spawn(async move { kept.next().await });
    let leaving = tokio::spawn(async move { gone.next().await });
    assert!(manual.until_waiting(2, PARK).await, "both readers park");

    leaving.abort();
    assert!(leaving.await.expect_err("aborted").is_cancelled());

    let cursor = journal.publish("tick", vec![1]);
    let event = staying.await.expect("joins").expect("an event").expect("not refused");
    assert_eq!(event.cursor, cursor);
    assert_eq!(journal.head(), cursor);
}

/// CONTRACT.md: a stream resumes from the cursor a caller last saw, filtered to the kinds it asks for.
#[tokio::test]
async fn a_cursor_resumes_after_itself_filtered_by_kind() {
    let (journal, manual) = journal(16);
    let first = journal.publish("health", vec![1]);
    journal.publish("tick", vec![2]);
    let third = journal.publish("health", vec![3]);
    journal.publish("tick", vec![4]);

    let mut sub = journal.subscribe(&first, kinds(&["health"]), far(&manual)).expect("subscribes");
    let event = sub.next().await.expect("an event").expect("not refused");
    assert_eq!((event.cursor, event.kind.as_str(), event.payload), (third, "health", vec![3]));

    let mut every = journal.subscribe(&first, Vec::new(), far(&manual)).expect("subscribes");
    let next = every.next().await.expect("an event").expect("not refused");
    assert_eq!(next.payload, vec![2], "no kinds asked is every kind");
}

/// The journal's floor (ergon:J/contract-refusal-is-an-event c1, D direct m/47 (c)): the oldest cursor a subscriber
/// may still resume after, so a board can say how far behind a follower may be before it falls out of range. A fresh
/// journal's floor is its head (before everything); once it holds more than it keeps, the floor rises with each
/// publish, a subscription after it is taken, and one after the cursor before it is out of range.
#[test]
fn the_floor_is_the_oldest_cursor_a_subscriber_may_still_resume_after() {
    let (journal, manual) = journal(2);
    assert_eq!(journal.floor(), format!("{ORIGIN}:0"), "a fresh journal resumes from before everything");
    assert_eq!(journal.floor(), journal.head());
    let first = journal.publish("tick", vec![1]);
    let second = journal.publish("tick", vec![2]);
    assert_eq!(journal.floor(), format!("{ORIGIN}:0"), "two kept of two: nothing dropped yet");
    journal.publish("tick", vec![3]);
    assert_eq!(journal.floor(), first, "the first dropped: resumable only after it");
    journal.publish("tick", vec![4]);
    assert_eq!(journal.floor(), second);
    assert!(journal.subscribe(&journal.floor(), Vec::new(), far(&manual)).is_ok(), "the floor itself is resumable");
    assert_eq!(
        journal.subscribe(&first, Vec::new(), far(&manual)).err(),
        Some(Refusal::OutOfRange),
        "below the floor is out of range"
    );
}

/// CONTRACT.md: an instance-scoped cursor from another instance, or from this one before a
/// restart, is cursor-not-mine; one older than what is kept is out-of-range.
#[tokio::test]
async fn a_foreign_cursor_is_not_mine_and_an_old_one_is_out_of_range() {
    let (journal, manual) = journal(2);
    let oldest = journal.publish("tick", vec![1]);
    journal.publish("tick", vec![2]);
    journal.publish("tick", vec![3]);
    journal.publish("tick", vec![4]);

    let refused = |after: &str| journal.subscribe(after, Vec::new(), far(&manual)).err();
    assert_eq!(refused("e5f6a7b8.boot1:2"), Some(Refusal::CursorNotMine), "another instance");
    assert_eq!(refused("a1b2c3d4.boot0:2"), Some(Refusal::CursorNotMine), "an earlier boot");
    assert_eq!(refused("a1b2c3d4.boot1:99"), Some(Refusal::CursorNotMine), "a sequence never issued");
    assert_eq!(refused("garbage"), Some(Refusal::CursorNotMine), "not a cursor of ours");
    assert_eq!(refused(&oldest), Some(Refusal::OutOfRange), "older than the two kept");
    assert_eq!(refused(&journal.head()), None);
}

/// health-is-state-with-parts: a watcher reads Get, then subscribes after its `as_of`, and sees
/// every change since and none from before.
#[tokio::test]
async fn a_watcher_reads_health_then_sees_only_later_changes() {
    let (journal, manual) = journal(16);
    let board = Board::new(journal.clone());
    board.set(State::Serving, "");
    board.set_part("memory/index", State::Failing, "rebuilding");

    let snapshot = board.get();
    assert_eq!(snapshot.state, pb::State::Serving as i32);
    assert_eq!(snapshot.parts.len(), 1);
    assert_eq!(snapshot.parts[0].state, pb::State::Failing as i32);
    journal.publish("tick", vec![]);

    let mut watch =
        journal.subscribe(&snapshot.as_of, kinds(&[crate::health::KIND]), far(&manual)).expect("subscribes");
    manual.advance(Duration::from_secs(5)).await;
    board.set_part("memory/index", State::Serving, "");
    let event = watch.next().await.expect("an event").expect("not refused");
    let change = pb::HealthReply::decode(event.payload.as_slice()).expect("a health reply");
    assert_eq!(change.parts[0].state, pb::State::Serving as i32);
    assert_eq!(
        change.parts[0].since - snapshot.parts[0].since,
        5_000,
        "since moves with the state, on the injected clock"
    );
    assert_eq!(board.get().as_of, event.cursor);
}

/// a-product-describes-itself-from-its-idl: Describe answers the descriptor and its SHA-256.
#[tokio::test]
async fn describe_answers_the_descriptor_and_its_sha256() {
    use pb::describe_server::Describe as _;
    let describe = Describe::new(b"abc".to_vec());
    let reply = describe.get(tonic::Request::new(pb::DescribeRequest {})).await.expect("answers").into_inner();
    assert_eq!(reply.file_descriptor_set, b"abc");
    assert_eq!(reply.digest, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
}

/// The refusals reach a gRPC caller by name, over a real socket: the status message IS the
/// refusal's name, and a stream with a token carries events.
#[tokio::test(flavor = "multi_thread")]
async fn the_refusals_reach_a_grpc_caller_by_name() {
    use pb::events_client::EventsClient;

    let (journal, manual) = journal(8);
    let service = crate::journal::EventsService::new(journal.clone(), crate::principal_tests::verifier(&manual, false));
    let (channel, _dir) = events_channel(service, true).await;
    let mut client = EventsClient::new(channel);
    // Each request carries its own token, minted over that request's own encoding.
    let mut nonce = 0u8;
    let mut request = |after: &str, life: u64| {
        let message = pb::EventsRequest { after: after.to_owned(), kinds: Vec::new() };
        let body = anemnez_extension::principal::grpc_body(&message.encode_to_vec());
        nonce += 1;
        let token = crate::principal_tests::mint(&manual, crate::journal::EVENTS_METHOD, body, life, nonce);
        let mut r = tonic::Request::new(message);
        r.metadata_mut().insert(anemnez_extension::principal::GRPC_METADATA_KEY, token.parse().expect("ascii"));
        r
    };
    let refused = client.events(request("e5f6a7b8.boot1:1", 60)).await.expect_err("refused");
    assert_eq!((refused.code(), refused.message()), (tonic::Code::FailedPrecondition, "cursor-not-mine"));

    let unsigned = client.events(pb::EventsRequest::default()).await.expect_err("refused");
    assert_eq!((unsigned.code(), unsigned.message()), (tonic::Code::InvalidArgument, "malformed: no principal token"));

    // A token lifted onto another request (a different cursor) is call-mismatch.
    let mut lifted = request("", 60);
    *lifted.get_mut() = pb::EventsRequest { after: journal.head(), kinds: Vec::new() };
    let mismatch = client.events(lifted).await.expect_err("refused");
    assert_eq!((mismatch.code(), mismatch.message()), (tonic::Code::PermissionDenied, "call-mismatch"));

    let mut stream = client.events(request("", 60)).await.expect("opens").into_inner();
    let cursor = journal.publish("tick", vec![7]);
    let event = stream.message().await.expect("reads").expect("an event");
    assert_eq!((event.cursor, event.payload), (cursor, vec![7]));

    // The stream ends at the token's expiry, a deadline on the injected clock.
    assert!(manual.until_waiting(1, PARK).await, "the stream parks on its expiry");
    manual.advance(Duration::from_secs(60)).await;
    let ended = stream.message().await.expect_err("ended");
    assert_eq!((ended.code(), ended.message()), (tonic::Code::Unauthenticated, "expired"));
    assert_eq!(
        ended.metadata().get(anemnez_extension::refusal::END_METADATA_KEY).and_then(|v| v.to_str().ok()),
        Some(anemnez_extension::refusal::WATCH_RENEW),
        "the end is typed as a renewal by its trailer, never by its message"
    );
}

/// Serve `service` on a socket in a temp dir, with the request-digest layer or without it, and
/// answer a channel to it.
async fn events_channel(
    service: crate::journal::EventsService,
    layered: bool,
) -> (tonic::transport::Channel, tempfile::TempDir) {
    use pb::events_server::EventsServer;
    let dir = tempfile::tempdir().expect("a temp dir");
    let socket = dir.path().join("events.sock");
    let listener = tokio::net::UnixListener::bind(&socket).expect("binds");
    let incoming = tokio_stream::wrappers::UnixListenerStream::new(listener);
    if layered {
        let layer = crate::DigestLayer::for_paths([crate::journal::EVENTS_METHOD]);
        let server = tonic::transport::Server::builder().layer(layer).add_service(EventsServer::new(service));
        tokio::spawn(server.serve_with_incoming(incoming));
    } else {
        let server = tonic::transport::Server::builder().add_service(EventsServer::new(service));
        tokio::spawn(server.serve_with_incoming(incoming));
    }
    (channel_to(socket).await, dir)
}

/// A connection a test server can serve: what `serve_with_incoming` takes.
pub(crate) trait Conn:
    tokio::io::AsyncRead + tokio::io::AsyncWrite + tonic::transport::server::Connected + Unpin + Send + 'static
{
}
impl<T> Conn for T where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + tonic::transport::server::Connected + Unpin + Send + 'static
{
}

/// A new socket in a temp dir and its accepted connections, each made by `wrap` (an `Accepted` for a judged one),
/// for a test server's `serve_with_incoming`. Answers the dir (keep it alive), the socket's path and the stream.
pub(crate) fn listen_as<F, S>(
    wrap: F,
) -> (tempfile::TempDir, std::path::PathBuf, impl futures_util::Stream<Item = std::io::Result<S>> + Send + 'static)
where
    F: Fn(tokio::net::UnixStream) -> S + Send + 'static,
    S: Conn,
{
    use futures_util::StreamExt as _;
    let dir = tempfile::tempdir().expect("a temp dir");
    let socket = dir.path().join("api.sock");
    let listener = tokio::net::UnixListener::bind(&socket).expect("binds");
    let incoming = tokio_stream::wrappers::UnixListenerStream::new(listener).map(move |accepted| accepted.map(&wrap));
    (dir, socket, incoming)
}

/// A channel to a server listening on the Unix socket at `socket`.
pub(crate) async fn channel_to(socket: std::path::PathBuf) -> tonic::transport::Channel {
    tonic::transport::Endpoint::from_static("http://[::]:50051")
        .connect_with_connector(tower::service_fn(move |_: tonic::transport::Uri| {
            let path = socket.clone();
            async move {
                Ok::<_, std::io::Error>(hyper_util::rt::TokioIo::new(tokio::net::UnixStream::connect(path).await?))
            }
        }))
        .await
        .expect("connects")
}

/// A newer caller's `EventsRequest`: one field this build does not know.
#[derive(Clone, PartialEq, prost::Message)]
struct NewerEventsRequest {
    #[prost(string, tag = "1")]
    after: String,
    #[prost(string, repeated, tag = "2")]
    kinds: Vec<String>,
    #[prost(string, tag = "99")]
    priority: String,
}

/// The body digest is over the bytes as received (D): a request carrying a field this build does not
/// know still verifies, so a newer caller works against an older product during a rollout.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_with_a_field_this_build_does_not_know_still_verifies() {
    let (journal, manual) = journal(8);
    let service = crate::journal::EventsService::new(journal.clone(), crate::principal_tests::verifier(&manual, false));
    let (channel, _dir) = events_channel(service, true).await;

    let message = NewerEventsRequest { after: String::new(), kinds: Vec::new(), priority: "high".into() };
    let body = anemnez_extension::principal::grpc_body(&message.encode_to_vec());
    let token = crate::principal_tests::mint(&manual, crate::journal::EVENTS_METHOD, body, 60, 1);
    let mut request = tonic::Request::new(message);
    request.metadata_mut().insert(anemnez_extension::principal::GRPC_METADATA_KEY, token.parse().expect("ascii"));

    let mut grpc = tonic::client::Grpc::new(channel);
    grpc.ready().await.expect("ready");
    let codec = tonic::codec::ProstCodec::<NewerEventsRequest, pb::Event>::default();
    let path = http::uri::PathAndQuery::from_static(crate::journal::EVENTS_METHOD);
    let mut stream = grpc.server_streaming(request, path, codec).await.expect("admitted").into_inner();
    let cursor = journal.publish("tick", vec![1]);
    let event = stream.message().await.expect("reads").expect("an event");
    assert_eq!(event.cursor, cursor);
}

/// Without the digest layer there is nothing to bind a token to, so the call is refused by name,
/// never verified against a re-encoding.
#[tokio::test(flavor = "multi_thread")]
async fn a_token_checked_method_served_without_the_layer_is_refused() {
    let (journal, manual) = journal(8);
    let service = crate::journal::EventsService::new(journal.clone(), crate::principal_tests::verifier(&manual, false));
    let (channel, _dir) = events_channel(service, false).await;
    let message = pb::EventsRequest::default();
    let body = anemnez_extension::principal::grpc_body(&message.encode_to_vec());
    let token = crate::principal_tests::mint(&manual, crate::journal::EVENTS_METHOD, body, 60, 1);
    let mut request = tonic::Request::new(message);
    request.metadata_mut().insert(anemnez_extension::principal::GRPC_METADATA_KEY, token.parse().expect("ascii"));
    let refused = pb::events_client::EventsClient::new(channel).events(request).await.expect_err("refused");
    let said = (refused.code(), refused.message());
    let reason = "malformed: no request digest: serve the method through DigestLayer, uncompressed";
    assert_eq!(said, (tonic::Code::InvalidArgument, reason), "the reason names the missing layer");
}

/// One uncompressed frame is digested over its message bytes; anything else is not.
#[test]
fn only_one_uncompressed_frame_is_digested() {
    use sha2::Digest as _;
    let frame = |flag: u8, message: &[u8]| {
        let mut out = vec![flag];
        out.extend_from_slice(&u32::try_from(message.len()).expect("small").to_be_bytes());
        out.extend_from_slice(message);
        out
    };
    let want: [u8; 32] = sha2::Sha256::digest(b"hello").into();
    assert_eq!(crate::digest::digest_frame(&frame(0, b"hello")), Some(crate::RequestDigest(want)));
    assert_eq!(crate::digest::digest_frame(&frame(1, b"hello")), None, "compressed");
    let mut two = frame(0, b"a");
    two.extend(frame(0, b"b"));
    assert_eq!(crate::digest::digest_frame(&two), None, "two frames");
    assert_eq!(crate::digest::digest_frame(&[0, 0, 0]), None, "short");
    assert_eq!(crate::digest::digest_frame(&[]), None, "empty");
}

/// An admitted descriptor of one method, `/h.v1.H/Land`, its options encoded by the proto's generated code: for the
/// rows that need a real descriptor (a released fixture would be a second copy of -serve).
pub(crate) fn land_descriptor() -> Vec<u8> {
    land_descriptor_with(pb::Effect::Write)
}

/// [`land_descriptor`], with Land's effect `effect`.
pub(crate) fn land_descriptor_with(effect: pb::Effect) -> Vec<u8> {
    land_descriptor_as(effect, pb::Callers::Product)
}

/// Land's descriptor, its effect `effect` and its callers `callers`.
pub(crate) fn land_descriptor_as(effect: pb::Effect, callers: pb::Callers) -> Vec<u8> {
    land_descriptor_in("h.v1", effect, callers)
}

/// The same, in `package`.
pub(crate) fn land_descriptor_in(package: &str, effect: pb::Effect, callers: pb::Callers) -> Vec<u8> {
    descriptor_of(package, &land_options(effect, callers))
}

/// Land's options, its effect `effect` and its callers `callers`.
pub(crate) fn land_options(effect: pb::Effect, callers: pb::Callers) -> pb::MethodOptions {
    pb::MethodOptions {
        description: "Land a train.".into(),
        result: Some(pb::Result { shape: Some(pb::result::Shape::Bound(50)) }),
        effect: effect as i32,
        route: Some(pb::Route { to: Some(pb::route::To::Leader("herald".into())) }),
        person_act: true,
        presence: pb::Presence::Minimal as i32,
        permission: pb::Permission::Ask as i32,
        callers: callers as i32,
        session: pb::Session::Opens as i32,
        blocks: true,
        runs_to_completion: true,
        examples: vec![pb::Example { args_json: r#"{"train": "train/h-x"}"#.into(), caption: "Land one".into() }],
        ask_within_secs: Some(90),
        // Every option, written out: a new one fails to compile here until its parity is said.
        orient: false,
        bound_secs: Some(120),
        causes: vec!["train.landed".into()],
        repeat: Some(pb::Repeat { how: Some(pb::repeat::How::SameBy(pb::repeat::SameBy { field: "train".into() })) }),
        resource_from: None,
        target_from: Some(pb::TargetFrom { field: "train".into() }),
        settle: pb::Settle::Resend as i32,
    }
}

/// One service H with one method Land in `package`, carrying `options`: a descriptor as a product's build writes it.
pub(crate) fn descriptor_of(package: &str, options: &pb::MethodOptions) -> Vec<u8> {
    descriptor_with(package, options, None)
}

/// [`descriptor_of`], its service carrying `product`'s service options (a whole product's, which `service_of` reads) when given.
pub(crate) fn descriptor_with(
    package: &str,
    options: &pb::MethodOptions,
    product: Option<&pb::ServiceOptions>,
) -> Vec<u8> {
    fn ld(field: u32, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        prost::encoding::encode_key(field, prost::encoding::WireType::LengthDelimited, &mut out);
        prost::encoding::encode_varint(bytes.len() as u64, &mut out);
        out.extend_from_slice(bytes);
        out
    }
    let mut method = prost_types::MethodDescriptorProto {
        name: Some("Land".into()),
        input_type: Some(format!(".{package}.Req")),
        output_type: Some(format!(".{package}.Req")),
        ..Default::default()
    }
    .encode_to_vec();
    method.extend(ld(4, &ld(51701, &options.encode_to_vec())));
    let mut service =
        prost_types::ServiceDescriptorProto { name: Some("H".into()), ..Default::default() }.encode_to_vec();
    service.extend(ld(2, &method));
    if let Some(service_options) = product {
        service.extend(ld(3, &ld(51702, &service_options.encode_to_vec())));
    }
    let mut file = prost_types::FileDescriptorProto {
        package: Some(package.into()),
        message_type: vec![prost_types::DescriptorProto {
            name: Some("Req".into()),
            field: vec![prost_types::FieldDescriptorProto {
                name: Some("train".into()),
                number: Some(1),
                r#type: Some(prost_types::field_descriptor_proto::Type::String as i32),
                label: Some(prost_types::field_descriptor_proto::Label::Optional as i32),
                ..Default::default()
            }],
            ..Default::default()
        }],
        ..Default::default()
    }
    .encode_to_vec();
    file.extend(ld(6, &service));
    ld(1, &file)
}

/// The kernel's hand-written options decoder reads exactly what the proto's generated code writes:
/// options encoded with `pb::MethodOptions` (from options.proto) parse to the same values.
#[test]
fn the_descriptor_check_reads_the_protos_own_encoding() {
    let methods = anemnez_extension::descriptor::check_descriptor(&land_descriptor()).expect("admitted");
    use anemnez_extension::options::*;
    assert_eq!(methods.len(), 1);
    assert_eq!(methods[0].path, "/h.v1.H/Land");
    let mut want = MethodOptions::new(
        "Land a train.",
        ResultShape::Bound(50),
        Effect::Write,
        Presence::Minimal,
        Permission::Ask,
        Callers::Product,
    );
    want.route = Route::Leader("herald".into());
    want.person_act = true;
    want.session = Some(Session::Opens);
    want.blocks = true;
    want.runs_to_completion = true;
    want.examples = vec![Example::new(r#"{"train": "train/h-x"}"#, "Land one")];
    want.ask_within_secs = Some(90);
    want.bound_secs = Some(120);
    want.causes = vec!["train.landed".into()];
    want.repeat = Repeat::SameBy { field: "train".into(), number: 1 };
    want.target_from = Some("train".into());
    want.settle = anemnez_extension::settle::Settle::Resend;
    assert_eq!(methods[0].options, want);
}

/// ORIENTATION.md `#orient-is-one-bounded-read` and `#guidance-is-a-service-option`, read the proto's own way: an orient
/// and a service's guidance, encoded by the proto's generated code, are what the kernel's hand-written decoder reads
/// (readers first: the kernel released them, 0.9.27, before any product sets them).
#[test]
fn the_kernel_reads_an_orient_and_guidance_as_the_proto_writes_them() {
    fn ld(field: u32, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        prost::encoding::encode_key(field, prost::encoding::WireType::LengthDelimited, &mut out);
        prost::encoding::encode_varint(bytes.len() as u64, &mut out);
        out.extend_from_slice(bytes);
        out
    }
    let orient = pb::MethodOptions {
        description: "What matters to you now.".into(),
        result: Some(pb::Result { shape: Some(pb::result::Shape::Bound(1)) }),
        effect: pb::Effect::Read as i32,
        presence: pb::Presence::Full as i32,
        permission: pb::Permission::Allow as i32,
        callers: pb::Callers::Agent as i32,
        orient: true,
        ..Default::default()
    };
    let guidance = "H keeps the probe.\nEach tool answers its help.";
    let service_options = pb::ServiceOptions {
        contract: "h".into(),
        version: "1.0.0".into(),
        cursor_scope: pb::CursorScope::Instance as i32,
        guidance: guidance.into(),
        ..Default::default()
    };
    let mut method = prost_types::MethodDescriptorProto {
        name: Some("Orient".into()),
        input_type: Some(".h.v1.Empty".into()),
        output_type: Some(".h.v1.Empty".into()),
        ..Default::default()
    }
    .encode_to_vec();
    method.extend(ld(4, &ld(51701, &orient.encode_to_vec())));
    let mut service =
        prost_types::ServiceDescriptorProto { name: Some("H".into()), ..Default::default() }.encode_to_vec();
    service.extend(ld(2, &method));
    service.extend(ld(3, &ld(51702, &service_options.encode_to_vec())));
    let mut file = prost_types::FileDescriptorProto {
        package: Some("h.v1".into()),
        message_type: vec![prost_types::DescriptorProto { name: Some("Empty".into()), ..Default::default() }],
        ..Default::default()
    }
    .encode_to_vec();
    file.extend(ld(6, &service));
    let set = ld(1, &file);
    let methods = anemnez_extension::descriptor::check_descriptor(&set).expect("admitted");
    assert!(methods[0].options.orient, "orient, as the proto wrote it");
    let read = anemnez_extension::descriptor::own_of(&set).map(|s| s.options).expect("its service");
    assert_eq!((read.guidance.as_str(), read.summary()), (guidance, "H keeps the probe."));
}

/// a-products-events-are-read-through-one-call: a Journal is not the one face's log, so `Events/Call`
/// is refused by its name, never answered as if it were.
#[tokio::test]
async fn a_journals_events_call_is_refused_by_name() {
    use pb::events_server::Events as _;
    let (journal, manual) = journal(8);
    let service = crate::journal::EventsService::new(journal, crate::principal_tests::verifier(&manual, false));
    let refused =
        service.call(tonic::Request::new(pb::CallRequest { request: vec![1, 2, 3] })).await.expect_err("refused");
    assert_eq!(refused.code(), tonic::Code::Unimplemented);
    assert!(refused.message().starts_with(anemnez_extension::refusal::EVENTS_CALL_UNSERVED), "{}", refused.message());
}

/// a-products-events-are-pushed-through-one-watch: a Journal refuses `Events/Watch` by the same name as
/// `Call`, never opening a stream it cannot feed.
#[tokio::test]
async fn a_journals_events_watch_is_refused_by_name() {
    use pb::events_server::Events as _;
    let (journal, manual) = journal(8);
    let service = crate::journal::EventsService::new(journal, crate::principal_tests::verifier(&manual, false));
    let refused = match service.watch(tonic::Request::new(pb::WatchRequest { request: vec![1] })).await {
        Err(status) => status,
        Ok(_) => panic!("a Journal opened a watch"),
    };
    assert_eq!(refused.code(), tonic::Code::Unimplemented);
    assert!(refused.message().starts_with(anemnez_extension::refusal::EVENTS_CALL_UNSERVED), "{}", refused.message());
}

/// An end the test says when, as the drain layer's would: a level on a watch.
fn stream_end() -> (crate::journal::StreamEnd, tokio::sync::watch::Sender<bool>) {
    let (tx, rx) = tokio::sync::watch::channel(false);
    let end = crate::journal::StreamEnd::new(move || {
        let mut rx = rx.clone();
        async move {
            drop(rx.wait_for(|ended| *ended).await);
        }
    });
    (end, tx)
}

/// CONTRACT.md §8.3: a stream its instance's drain asks to end sends every event the journal holds after its
/// cursor, then ends `draining`, retryable, never cut short and never held to the window; a reader parked on the journal is
/// woken by the ask; and a stream opened once the drain has asked ends at once.
#[tokio::test]
async fn a_stream_asked_to_end_by_the_drain_sends_what_it_holds_then_ends_draining() {
    let (journal, manual) = journal(8);
    let (end, ask) = stream_end();
    let mut sub = journal.subscribe("", Vec::new(), far(&manual)).expect("subscribes").ending_on(Some(end.clone()));
    let first = journal.publish("tick", vec![1]);
    let second = journal.publish("tick", vec![2]);
    ask.send_replace(true);
    assert_eq!(sub.next().await.expect("an event").map(|e| e.cursor), Ok(first), "held events are sent");
    assert_eq!(sub.next().await.expect("an event").map(|e| e.cursor), Ok(second));
    assert_eq!(sub.next().await, None, "then it ends");
    assert!(sub.drained(), "drained, said so");
    assert_eq!(sub.next().await, None, "and stays ended");

    let (end, ask) = stream_end();
    let mut parked =
        journal.subscribe(&journal.head(), Vec::new(), far(&manual)).expect("subscribes").ending_on(Some(end));
    let reader = tokio::spawn(async move { parked.next().await });
    tokio::task::yield_now().await;
    ask.send_replace(true);
    assert_eq!(reader.await.expect("joins").map(|_| ()), None, "a parked reader is woken by the ask and ends");

    let mut late =
        journal.subscribe(&journal.head(), Vec::new(), far(&manual)).expect("subscribes").ending_on(Some(end_now()));
    assert_eq!(late.next().await.map(|_| ()), None, "opened after the ask, it ends at once");
    assert!(late.drained());
}

/// E: a draining stream ends at the journal's place when it first reads the ask, however busy the journal stays:
/// what is published after that is never sent, so `draining` comes at the noted sequence, not when a reader catches
/// up with a publisher that never stops.
#[tokio::test]
async fn a_draining_stream_ends_at_the_journal_s_place_when_asked_however_busy() {
    let (journal, manual) = journal(64);
    let (end, ask) = stream_end();
    let mut sub = journal.subscribe("", Vec::new(), far(&manual)).expect("subscribes").ending_on(Some(end));
    let held = journal.publish("tick", vec![0]);
    ask.send_replace(true);
    assert_eq!(sub.next().await.expect("an event").map(|e| e.cursor), Ok(held), "what was held is sent");
    for i in 1..=20u8 {
        journal.publish("tick", vec![i]);
    }
    assert_eq!(sub.next().await.map(|_| ()), None, "nothing published after the ask is sent");
    assert!(sub.drained(), "ended by the drain");
}

fn end_now() -> crate::journal::StreamEnd {
    crate::journal::StreamEnd::new(|| async {})
}

/// The Events service reads the drain's end from its request, where the product's drain layer puts it: the
/// stream ends UNAVAILABLE `draining`. Without one, nothing changes (every other Events row).
#[tokio::test(flavor = "multi_thread")]
async fn the_events_service_ends_a_stream_by_the_end_in_its_request() {
    use crate::pb::events_server::Events as _;
    use tokio_stream::StreamExt as _;
    let (journal, manual) = journal(8);
    let service = crate::journal::EventsService::new(journal, crate::principal_tests::verifier(&manual, true));
    let mut request = tonic::Request::new(pb::EventsRequest::default());
    request.extensions_mut().insert(end_now());
    let mut stream = service.events(request).await.expect("opens").into_inner();
    let ended = stream.next().await.expect("an item").expect_err("ended");
    assert_eq!((ended.code(), ended.message()), (tonic::Code::Unavailable, anemnez_extension::refusal::DRAINING));
    assert!(stream.next().await.is_none(), "and the stream ends");
}

/// A m/22350, K m/22348: a boot's cursor scope is the instance's last eight and the whole wall clock in hex, so two boots
/// 2^32 ns apart (where a low-32-bit boot wraps to the same value) never share a scope.
#[test]
fn a_boots_origin_never_wraps_onto_another_boots() {
    let manual = ManualClock::starting_at_unix_secs(1_700_000_000);
    let first = Journal::for_boot("0123456789abcdef", 8, manual.clock());
    let nanos = 1_700_000_000_i128 * 1_000_000_000;
    assert_eq!(first.origin(), format!("89abcdef.{nanos:x}"));
    manual.sleep_host(Duration::from_nanos(1 << 32));
    let second = Journal::for_boot("0123456789abcdef", 8, manual.clock());
    assert_ne!(first.origin(), second.origin(), "a later boot is another scope");
    assert_eq!(crate::origin_for("", &manual.clock()).split_once('.').map(|(i, _)| i), Some("standalone"));
}

/// K m/23155: a carried call's reads are the descriptor's own: Land, a write, is never one, so a carried Land is
/// refused carried-write-unbound by the plane's rule.
#[test]
fn a_descriptors_write_is_never_a_carried_read() {
    let reads = crate::plane::Reads::of(&land_descriptor());
    assert!(!reads.reads("/h.v1.H/Land"), "a write is not a read");
    assert_eq!(
        crate::plane::carried_admits(anemnez_extension::peer::Role::Carried, "/h.v1.H/Land", &reads),
        Err(anemnez_extension::peer::CARRIED_WRITE_UNBOUND)
    );
}

/// E m/40801: a carried caller reaches Events/Events on a log face as its one bounded read; the retiring Journal's held
/// stream refuses it by name (carried-write-unbound), a house reader by its own (house-reads-faces-only), and a caller
/// of any other role opens it as before.
#[tokio::test(flavor = "multi_thread")]
async fn a_journals_stream_refuses_a_carried_caller_by_name() {
    use crate::pb::events_server::Events as _;
    let (journal, manual) = journal(8);
    let service = crate::journal::EventsService::new(journal, crate::principal_tests::verifier(&manual, true));
    let code = Ok(anemnez_extension::peer::Code { identifier: "ai.anemnez.aegisd".into(), team: "TEAM1".into() });
    let judged = |role| {
        let peer = anemnez_extension::peer::Peer::from_token([501, 501, 20, 501, 20, 41, 100_001, 7], code.clone());
        crate::accepted::Accepted::new((), peer, role).judged().clone()
    };
    let mut carried = tonic::Request::new(pb::EventsRequest::default());
    carried.extensions_mut().insert(judged(anemnez_extension::peer::Role::Carried));
    let refused = service.events(carried).await.err().expect("refused");
    assert_eq!(refused.code(), tonic::Code::PermissionDenied);
    assert!(refused.message().starts_with("carried-write-unbound: "), "{}", refused.message());
    // A house reader reads the log face, never the Journal (D m/40623): refused by its own name.
    let mut house = tonic::Request::new(pb::EventsRequest::default());
    house.extensions_mut().insert(judged(anemnez_extension::peer::Role::HouseReader));
    let refused = service.events(house).await.err().expect("refused");
    assert_eq!(refused.code(), tonic::Code::PermissionDenied);
    assert!(refused.message().starts_with("house-reads-faces-only: "), "{}", refused.message());
    let mut direct = tonic::Request::new(pb::EventsRequest::default());
    direct.extensions_mut().insert(judged(anemnez_extension::peer::Role::Other));
    assert!(service.events(direct).await.is_ok(), "a direct caller opens it as before");
}

/// D m/65369 descriptor-from-the-product: the faces answer the plane's one read set, from the descriptor their Describe
/// serves, so the SDK's drain layer reads the very set the plane admits a carried call by.
#[test]
fn the_faces_read_set_is_their_describes() {
    let faces = |effect: pb::Effect| {
        let (journal, manual) = journal(4);
        let board = Board::new(journal.clone());
        let events = crate::journal::EventsService::new(journal, crate::principal_tests::verifier(&manual, false));
        crate::ApiFaces::new(Describe::new(land_descriptor_with(effect)), board, events)
    };
    assert!(faces(pb::Effect::Read).reads().reads("/h.v1.H/Land"), "a read method");
    assert!(!faces(pb::Effect::Act).reads().reads("/h.v1.H/Land"), "an act is no read");
    assert!(faces(pb::Effect::Act).reads().reads(crate::plane::CURSOR_NEXT), "a reading face, whatever the descriptor");
}
