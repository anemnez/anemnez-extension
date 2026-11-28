//! The events adapter against a real producer: a contract `Events` service whose `Call` is the face's
//! own `wire::serve`, over a Unix socket.

use std::sync::Arc;
use std::time::Duration;

use anemnez_clock::ManualClock;
use anemnez_extension_serve::pb;
use hydramq_events::wire::AsyncRemote;
use hydramq_events::{Events, Field, Position, Read, body};

use super::{EventsCall, EventsFrames};

struct Producer(Arc<Events>);

#[tonic::async_trait]
impl pb::events_server::Events for Producer {
    type EventsStream = tokio_stream::Empty<Result<pb::Event, tonic::Status>>;

    async fn events(
        &self,
        _: tonic::Request<pb::EventsRequest>,
    ) -> Result<tonic::Response<Self::EventsStream>, tonic::Status> {
        Err(tonic::Status::unimplemented("this producer serves Call"))
    }

    type WatchStream = tokio_stream::wrappers::ReceiverStream<Result<pb::WatchFrame, tonic::Status>>;

    /// The face's watch, driven on a thread of its own (it waits on the log's clock, never on a runtime
    /// worker), sent through a bounded channel so a slow consumer stalls only its own stream. It ends at
    /// the first frame after its consumer has gone.
    async fn watch(
        &self,
        request: tonic::Request<pb::WatchRequest>,
    ) -> Result<tonic::Response<Self::WatchStream>, tonic::Status> {
        let (events, request) = (Arc::clone(&self.0), request.into_inner().request);
        hydramq_events::wire::watch(&events, &request).map_err(|e| tonic::Status::invalid_argument(e.to_string()))?;
        let (tx, rx) = tokio::sync::mpsc::channel(4);
        std::thread::spawn(move || {
            let Ok(watching) = hydramq_events::wire::watch(&events, &request) else { return };
            for frame in watching {
                if tx.blocking_send(Ok(pb::WatchFrame { frame })).is_err() {
                    return;
                }
            }
        });
        Ok(tonic::Response::new(tokio_stream::wrappers::ReceiverStream::new(rx)))
    }

    async fn call(
        &self,
        request: tonic::Request<pb::CallRequest>,
    ) -> Result<tonic::Response<pb::CallReply>, tonic::Status> {
        let (events, request) = (Arc::clone(&self.0), request.into_inner().request);
        let reply = tokio::task::spawn_blocking(move || hydramq_events::wire::serve(&events, &request))
            .await
            .map_err(|e| tonic::Status::internal(e.to_string()))?;
        Ok(tonic::Response::new(pb::CallReply { reply }))
    }
}

use crate::test_socket::channel;

/// a-products-events-are-read-through-one-call: a consumer reads a producer's events through
/// `Events/Call` with the face's own AsyncRemote and the client's adapter, nothing of its own.
#[tokio::test(flavor = "multi_thread")]
async fn a_consumer_reads_a_producers_events_through_one_call() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let manual = ManualClock::new();
    let events = Arc::new(
        Events::open(
            &dir.path().join("log"),
            "agora",
            "agora/test",
            hydramq_events::Settings::default(),
            &manual.clock(),
        )
        .expect("the log opens"),
    );
    let started = body("agora.server", &[("pid", Field::Int(7))]).expect("encodes");
    events.publish_next("server/stoa", "started", &started, 1).expect("published");

    let socket = dir.path().join("p.sock");
    let incoming =
        tokio_stream::wrappers::UnixListenerStream::new(tokio::net::UnixListener::bind(&socket).expect("binds"));
    tokio::spawn(
        tonic::transport::Server::builder()
            .add_service(pb::events_server::EventsServer::new(Producer(Arc::clone(&events))))
            .serve_with_incoming(incoming),
    );
    let remote = AsyncRemote::new(EventsCall::new(channel(socket).await, manual.clock()));

    let latest = remote.latest("server/stoa").await.expect("read").expect("a latest");
    assert_eq!(
        (latest.subject.as_str(), latest.kind.as_str(), latest.body.as_slice()),
        ("server/stoa", "started", started.as_slice())
    );
    let from = Position { log: "agora/test".into(), offset: 0 };
    match remote.read(&from, 10, Duration::ZERO).await.expect("read") {
        Read::Events { events, .. } => assert_eq!(events.len(), 1),
        other => panic!("one event from the start: {other:?}"),
    }
}

/// a-products-events-are-pushed-through-one-watch: a consumer's watch through `Events/Watch` hands it
/// each event as the producer publishes it, through the face's own Watcher and the client's frames,
/// with nothing polled.
#[tokio::test(flavor = "multi_thread")]
async fn a_consumer_is_pushed_a_producers_events_through_one_watch() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let manual = ManualClock::new();
    let events = one_event_log(dir.path(), &manual);

    let socket = dir.path().join("w.sock");
    let mut watcher = watching(&socket, Producer(Arc::clone(&events)), &manual).await;

    match watcher.next().await.expect("pushed") {
        Read::Events { events, .. } => assert_eq!(events.len(), 1, "what was there"),
        other => panic!("events: {other:?}"),
    }
    let second = body("agora.server", &[("pid", Field::Int(8))]).expect("encodes");
    events.publish_next("server/stoa", "started", &second, 2).expect("published");
    match watcher.next().await.expect("pushed") {
        Read::Events { events, .. } => {
            assert_eq!(events.first().map(|(_, e)| e.body.clone()), Some(second), "pushed as it landed")
        }
        other => panic!("events: {other:?}"),
    }
    assert_eq!(watcher.at().offset, 2, "the cursor to commit is past both");
}

/// a-products-events-are-pushed-through-one-watch: a product that serves neither face (the fixture's
/// Journal) is told apart by a typed refusal, `watch-unserved` and `events-call-unserved`, never an
/// Unclear a consumer would retry forever (D).
#[tokio::test(flavor = "multi_thread")]
async fn an_unserved_watch_or_call_is_refused_by_name_not_unclear() {
    use anemnez_extension_fixture::{Variant, serve};
    use hydramq_events::{EventsError, Refused};
    let dir = tempfile::tempdir().expect("a temp dir");
    let manual = ManualClock::new();
    let running = serve(dir.path(), manual.clock(), Variant::Good).await.expect("serves");
    let from = Position { log: "fixture".into(), offset: 0 };
    let request = hydramq_events::wire::watch_request(&from, 10, Duration::from_secs(10)).expect("a request");
    let channel = running.channel().await.expect("connects");
    let watched = EventsFrames::open(channel.clone(), manual.clock(), &request, Duration::from_secs(5)).await;
    let why = match watched {
        Err(EventsError::Refused(Refused::ByProducer { why })) => why,
        Err(other) => panic!("a typed refusal, not {other:?}"),
        Ok(_) => panic!("the Journal opened a watch"),
    };
    assert!(why.starts_with(anemnez_extension::refusal::WATCH_UNSERVED), "{why}");
    let called = AsyncRemote::new(EventsCall::new(channel, manual.clock())).latest("x").await;
    match called {
        Err(EventsError::Refused(Refused::ByProducer { why })) => {
            assert!(why.starts_with(anemnez_extension::refusal::EVENTS_CALL_UNSERVED), "{why}");
        }
        other => panic!("a typed refusal, not {other:?}"),
    }
}

/// A watch ended for renewal is told by its trailer alone (A m/25170, D m/25187): the serve side's own `expired` end
/// renews; the bare message `expired` (a call's, or a producer older than the trailer) and another value never do.
#[test]
fn a_renewal_is_read_by_its_trailer_never_its_message() {
    use anemnez_extension::refusal::{END_METADATA_KEY, EXPIRED, WATCH_RENEW};
    let served = anemnez_extension_serve::journal::Refusal::Expired.status();
    assert!(super::renews(&served), "the serve side's expiry end renews");
    assert!(!super::renews(&tonic::Status::unauthenticated(EXPIRED)), "the message alone never renews");
    let mut other = tonic::Status::unauthenticated(EXPIRED);
    other.metadata_mut().insert(END_METADATA_KEY, tonic::metadata::MetadataValue::from_static("drain"));
    assert!(!super::renews(&other), "only {WATCH_RENEW} renews");
}

/// A producer whose watch sends what its log holds, then ends the stream as the serve side does at the token's
/// life: serve's own `journal::Refusal::Expired` status, its `anemnez-end: watch-renew` trailer included.
struct Renewing(Arc<Events>);

#[tonic::async_trait]
impl pb::events_server::Events for Renewing {
    type EventsStream = tokio_stream::Empty<Result<pb::Event, tonic::Status>>;

    async fn events(
        &self,
        _: tonic::Request<pb::EventsRequest>,
    ) -> Result<tonic::Response<Self::EventsStream>, tonic::Status> {
        Err(tonic::Status::unimplemented("this producer serves Watch"))
    }

    type WatchStream = tokio_stream::Iter<std::vec::IntoIter<Result<pb::WatchFrame, tonic::Status>>>;

    async fn watch(
        &self,
        request: tonic::Request<pb::WatchRequest>,
    ) -> Result<tonic::Response<Self::WatchStream>, tonic::Status> {
        let request = request.into_inner().request;
        let mut watching = hydramq_events::wire::watch(&self.0, &request)
            .map_err(|e| tonic::Status::invalid_argument(e.to_string()))?;
        let first = watching.next().ok_or_else(|| tonic::Status::internal("no first frame"))?;
        let ended = anemnez_extension_serve::journal::Refusal::Expired.status();
        Ok(tonic::Response::new(tokio_stream::iter(vec![Ok(pb::WatchFrame { frame: first }), Err(ended)])))
    }

    async fn call(&self, _: tonic::Request<pb::CallRequest>) -> Result<tonic::Response<pb::CallReply>, tonic::Status> {
        Err(tonic::Status::unimplemented("this producer serves Watch"))
    }
}

/// A watch the product ends at its token's life reaches the consumer as `Read::Renew` from where it reached,
/// through the client's frames and the face's own Watcher over a real socket: the trailer crosses gRPC, and the
/// consumer re-opens from `next`, never reading an Unclear (A m/25170, m/25222; D m/25187).
#[tokio::test(flavor = "multi_thread")]
async fn a_watch_ended_for_renewal_reaches_the_consumer_as_renew() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let manual = ManualClock::new();
    let events = one_event_log(dir.path(), &manual);
    let socket = dir.path().join("r.sock");
    let mut watcher = watching(&socket, Renewing(Arc::clone(&events)), &manual).await;
    let Read::Events { next: reached, .. } = watcher.next().await.expect("pushed") else { panic!("events first") };
    let renewed = watcher.next().await.expect("a renewal is an answer, never an error");
    assert_eq!(renewed, Read::Renew { next: reached }, "renew from where the events reached");
}

/// A log at `dir` on `manual`'s clock holding one event, `server/stoa` started.
fn one_event_log(dir: &std::path::Path, manual: &ManualClock) -> Arc<Events> {
    let events = Arc::new(
        Events::open(&dir.join("log"), "agora", "agora/test", hydramq_events::Settings::default(), &manual.clock())
            .expect("the log opens"),
    );
    let first = body("agora.server", &[("pid", Field::Int(7))]).expect("encodes");
    events.publish_next("server/stoa", "started", &first, 1).expect("published");
    events
}

/// `producer` served on `socket`, and a consumer's Watcher over the client's frames, from the log's start.
async fn watching<P: pb::events_server::Events>(
    socket: &std::path::Path,
    producer: P,
    manual: &ManualClock,
) -> hydramq_events::wire::Watcher<EventsFrames> {
    let incoming =
        tokio_stream::wrappers::UnixListenerStream::new(tokio::net::UnixListener::bind(socket).expect("binds"));
    tokio::spawn(
        tonic::transport::Server::builder()
            .add_service(pb::events_server::EventsServer::new(producer))
            .serve_with_incoming(incoming),
    );
    let from = Position { log: "agora/test".into(), offset: 0 };
    let beat = Duration::from_secs(10);
    let request = hydramq_events::wire::watch_request(&from, 10, beat).expect("a request");
    let frames =
        EventsFrames::open(channel(socket.to_path_buf()).await, manual.clock(), &request, Duration::from_secs(5))
            .await
            .expect("the watch opens");
    hydramq_events::wire::Watcher::new(frames, from, beat)
}

/// A face that sends `events` on Events/Events, then `broken` if any, with the read-at header when `read_at` is some.
struct Sending {
    events: Vec<&'static str>,
    broken: Option<tonic::Status>,
    read_at: Option<&'static str>,
}

#[tonic::async_trait]
impl pb::events_server::Events for Sending {
    type EventsStream = tokio_stream::Iter<std::vec::IntoIter<Result<pb::Event, tonic::Status>>>;

    async fn events(
        &self,
        _: tonic::Request<pb::EventsRequest>,
    ) -> Result<tonic::Response<Self::EventsStream>, tonic::Status> {
        let event = |n: &str| pb::Event { cursor: n.into(), kind: "moved".into(), payload: Vec::new() };
        let mut sent: Vec<Result<pb::Event, tonic::Status>> = Vec::new();
        for n in &self.events {
            sent.push(Ok(event(n)));
        }
        sent.extend(self.broken.clone().map(Err));
        let mut response = tonic::Response::new(tokio_stream::iter(sent));
        if let Some(at) = self.read_at {
            response.metadata_mut().insert(crate::READ_AT, at.parse().expect("ascii"));
        }
        Ok(response)
    }

    type WatchStream = tokio_stream::Empty<Result<pb::WatchFrame, tonic::Status>>;

    async fn watch(
        &self,
        _: tonic::Request<pb::WatchRequest>,
    ) -> Result<tonic::Response<Self::WatchStream>, tonic::Status> {
        Err(tonic::Status::unimplemented("this producer serves Events"))
    }

    async fn call(&self, _: tonic::Request<pb::CallRequest>) -> Result<tonic::Response<pb::CallReply>, tonic::Status> {
        Err(tonic::Status::unimplemented("this producer serves Events"))
    }
}

/// One events page read from `producer`, served on a socket in `dir`, under a real-time guard.
async fn page_from(dir: &std::path::Path, producer: Sending) -> crate::EventsPage {
    let socket = dir.join("a.sock");
    let incoming =
        tokio_stream::wrappers::UnixListenerStream::new(tokio::net::UnixListener::bind(&socket).expect("binds"));
    tokio::spawn(
        tonic::transport::Server::builder()
            .add_service(pb::events_server::EventsServer::new(producer))
            .serve_with_incoming(incoming),
    );
    let clock = ManualClock::new().clock();
    let page = crate::events_page(
        channel(socket).await,
        "/anemnez.extension.v1.Events/Events",
        Vec::new(),
        Default::default(),
        &clock,
        10,
        Duration::from_secs(5),
    );
    anemnez_clock::Clock::system().timeout(Duration::from_secs(5), page).await.expect("ends").expect("a page")
}

/// M m/42397: an events page carries the face's read-at header as `read_at`, beside its cursor, and the stream's end
/// ends the page.
#[tokio::test(flavor = "multi_thread")]
async fn an_events_page_says_where_the_face_read() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let page = page_from(dir.path(), Sending { events: vec!["1", "2"], broken: None, read_at: Some("mb16@42") }).await;
    assert_eq!(page.read_at.as_deref(), Some("mb16@42"));
    assert_eq!((page.events.len(), page.next.as_str(), page.ended), (2, "2", crate::PageEnd::Ended));
}

/// D m/42486, M m/42499 (rule 5): a stream that fails mid-page is Broken, carrying the product's status by name, with
/// the events before it and their cursor kept, never Ended (which says everything after the cursor was read). Red when
/// a mid-page failure reads as Ended.
#[tokio::test(flavor = "multi_thread")]
async fn a_stream_that_breaks_mid_page_is_said_broken_never_ended() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let behind = tonic::Status::unavailable("replica-behind: this follower is behind the cursor");
    let page = page_from(dir.path(), Sending { events: vec!["1", "2"], broken: Some(behind), read_at: None }).await;
    assert_eq!((page.events.len(), page.next.as_str()), (2, "2"), "the events before the break are kept");
    assert_eq!(
        page.ended,
        crate::PageEnd::Broken {
            code: "Unavailable".into(),
            message: "replica-behind: this follower is behind the cursor".into()
        }
    );
}

/// A status as a product answers one, carrying `teaching` in its details, or none.
fn status_with(
    code: tonic::Code,
    message: &str,
    teaching: Option<&anemnez_extension::teaching::Teaching>,
) -> tonic::Status {
    match teaching {
        None => tonic::Status::new(code, message),
        Some(t) => {
            let details = anemnez_extension::teaching::status_details(code as i32, message, t);
            tonic::Status::with_details(code, message, bytes::Bytes::from(details))
        }
    }
}

/// D m/49764 (step 2, ergon:M/busy-typed-client): a product's "the same call, later" (its teaching's
/// Failed(Later { after_ms })) is EventsError::Busy with that wait, on a call and on a watch alike, read from the
/// details by value. Red when it stays Unclear, or when the wait is dropped.
#[test]
fn a_product_asking_to_be_asked_later_is_busy_with_its_wait() {
    use anemnez_extension::teaching::{Recovery, Teaching, Whose};
    let later = Teaching::failed("shed", "ask again later", Recovery::Later { after_ms: 250 }, Whose::Operator);
    let status = status_with(tonic::Code::Unavailable, "shed: this product is busy", Some(&later));
    let busy = hydramq_events::EventsError::Busy { retry_after: Some(Duration::from_millis(250)) };
    assert_eq!(super::refused_or_unclear("Events/Call", "unserved", &status), busy, "on a call");
    assert_eq!(super::busy(&status), Some(busy), "on a watch");
    assert_eq!(
        super::busy(&anemnez_extension_serve::digest::unread())
            .map(|e| matches!(e, hydramq_events::EventsError::Busy { retry_after: Some(_) })),
        Some(true),
        "the face's own unread"
    );
}

/// D m/49764, rule 5: only that teaching is busy. A refusal, a retry by class, an unclear teaching, an unreadable
/// one, and a status with no teaching (whatever its code or words, "busy" among them) stay Unclear. Red when Busy is
/// read off a code or the message.
#[test]
fn busy_is_read_by_value_never_off_a_code_or_words() {
    use anemnez_extension::teaching::{Recovery, RetryClass, Teaching, Whose};
    let not_busy = [
        Teaching::refused("bad", "a good one", RetryClass::Scoped, Whose::Caller),
        Teaching::failed("flaky", "again", Recovery::Retry(RetryClass::Blanket), Whose::Operator),
        Teaching::unclear("unanswered", "read it back", Whose::Operator),
    ];
    let mut statuses: Vec<tonic::Status> =
        not_busy.iter().map(|t| status_with(tonic::Code::Unavailable, "busy: ask again later", Some(t))).collect();
    statuses.push(status_with(tonic::Code::ResourceExhausted, "busy: ask again later", None));
    statuses.push(status_with(tonic::Code::Unavailable, "busy", None));
    statuses.push(tonic::Status::with_details(
        tonic::Code::Unavailable,
        "busy",
        bytes::Bytes::from_static(b"\xff\xff"),
    ));
    for status in &statuses {
        assert_eq!(super::busy(status), None, "{status:?}");
        assert!(
            matches!(
                super::refused_or_unclear("Events/Call", "unserved", status),
                hydramq_events::EventsError::Unclear(_)
            ),
            "{status:?}"
        );
    }
}
