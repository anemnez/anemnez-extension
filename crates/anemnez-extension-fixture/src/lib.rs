//! The fixture product: a tiny Anemnez extension with one of each method shape the contract
//! describes, and variants a bridge must refuse at connect. Every bridge's mount test (Substrate's
//! Lua mount, Agora's MCP face) and the conformance proof run against it, so a bridge and the
//! contract cannot drift (B, C, D, H, 2026-11-07).
//!
//! [`serve`] runs it in-process on a Unix socket in a directory the test owns, with time from the
//! clock the test hands it. The methods, in `proto/anemnez/fixture/v1/good.proto`:
//!
//! | method | shape |
//! |---|---|
//! | `Items(cursor)` | a cursor Sequence, route `any`, read, allow |
//! | `Recent()` | `bound(5)` |
//! | `Get(id)` | `one`, presence minimal |
//! | `Hold(repo, why)` | a write, ask, keyed `leader("fixture-repo", key = repo)`, `blocks` |
//! | `Run()` | `runs_to_completion`: bounded only by its own end, with no budget |
//! | `Wait(timeout_ms)` | owns its budget through the field, not the flag (C) |
//! | `Snapshot()` | a reply whose bytes fields are tagged `image/png`, one singular, one repeated |
//! | `Orient()` | the product's orient: an agent read, no input, `bound(1)`, answering [`ORIENT_NOW`], held by [`Running::hold_orient`] |
//! | `Ping()` | no anemnez options: not exposed |
//!
//! plus the contract's `Describe`, `Health` and `Events`. Every unary reply carries the caller's
//! principal token's digest as `anemnez-principal-digest` metadata, so a bridge can prove its call
//! path carried the token end to end. [`serve`] verifies no unary token; [`serve_verifying`] checks every one as a
//! product does, against keys the proof hands in.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anemnez_clock::Clock;
use anemnez_extension::health::State;
use anemnez_extension::principal::{Refusal, Token};
use anemnez_extension_serve::principal::{self, KeyRecord, Keys, Verifier};
use anemnez_extension_serve::{Board, Describe, DigestLayer, EventsService, Journal, MemoryNonces};

/// The fixture's generated gRPC code. tonic's generated router is one long `call` per service, which
/// is the generator's shape, not ours, so the size lint is allowed here only.
#[allow(clippy::all, clippy::too_many_lines, missing_docs)]
pub mod pb {
    tonic::include_proto!("anemnez.fixture.v1");
}

pub mod minter;
pub use minter::{TestKeys, TestMinter};

/// The reply metadata key carrying the caller's principal token's digest.
pub const DIGEST_KEY: &str = "anemnez-principal-digest";

/// Which descriptor the fixture serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Variant {
    /// Every method shape, all well-formed.
    Good,
    /// Contract `fixture` at 2.0.0, outside a `^1` range.
    WrongMajor,
    /// A repeated result declared `one`.
    Unbounded,
    /// A person's act that says `allow`.
    PersonActAllow,
    /// `GetURL` and `GetUrl`, which snake_case to the same name.
    CollidingNames,
    /// Contract `string`, a reserved name.
    ReservedName,
}

impl Variant {
    /// Every variant.
    pub const ALL: [Variant; 6] = [
        Variant::Good,
        Variant::WrongMajor,
        Variant::Unbounded,
        Variant::PersonActAllow,
        Variant::CollidingNames,
        Variant::ReservedName,
    ];

    /// The variant's FileDescriptorSet, as protoc wrote it.
    pub fn file_descriptor_set(self) -> &'static [u8] {
        match self {
            Variant::Good => include_bytes!(concat!(env!("OUT_DIR"), "/good.fds")),
            Variant::WrongMajor => include_bytes!(concat!(env!("OUT_DIR"), "/wrong_major.fds")),
            Variant::Unbounded => include_bytes!(concat!(env!("OUT_DIR"), "/unbounded.fds")),
            Variant::PersonActAllow => {
                include_bytes!(concat!(env!("OUT_DIR"), "/person_act_allow.fds"))
            }
            Variant::CollidingNames => {
                include_bytes!(concat!(env!("OUT_DIR"), "/colliding_names.fds"))
            }
            Variant::ReservedName => include_bytes!(concat!(env!("OUT_DIR"), "/reserved_name.fds")),
        }
    }

    /// The contract the variant's manifest names.
    pub fn contract(self) -> &'static str {
        match self {
            Variant::ReservedName => "string",
            _ => "fixture",
        }
    }

    /// The contract's version.
    pub fn version(self) -> &'static str {
        match self {
            Variant::WrongMajor => "2.0.0",
            _ => "1.0.0",
        }
    }
}

/// A running fixture. Dropping it stops the server.
pub struct Running {
    /// The Unix socket it serves on.
    pub socket: PathBuf,
    /// Its instance id: a token's audience is `<contract>@<major>/<instance id>`.
    pub instance_id: String,
    /// The manifest's contract name and version.
    pub contract: &'static str,
    pub version: &'static str,
    /// Its events journal, so a test can publish or read.
    pub journal: Journal,
    /// Whether `Orient` holds its answer ([`Running::hold_orient`]), and the fixture's word that it holds one.
    orient: Arc<OrientHold>,
    server: tokio::task::JoinHandle<()>,
    /// Ends the server gracefully, every open connection with it (an abort alone ends only the accept loop, and each
    /// connection, served on a task of its own, goes on answering: N m/41684).
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    /// The clock [`Running::stop`] bounds its graceful end on.
    clock: Clock,
    /// Each open connection's own handle, so a cut reaches every one.
    open: Open,
}

/// The fixture's open connections, each by a duplicate of its socket the fixture owns: shutting one down wakes every
/// read on that connection with an end, so a held call fails rather than answers. It's a duplicate, never a borrowed
/// descriptor, so it can't touch a socket reused by anything else. Each entry goes when its served stream ends (D
/// m/42087), so a connection the server closes normally isn't held open by its duplicate, and the set never grows.
#[derive(Clone, Default)]
struct Open(Arc<Mutex<(u64, std::collections::HashMap<u64, std::os::unix::net::UnixStream>)>>);

impl Open {
    fn keep(&self, stream: tokio::net::UnixStream) -> std::io::Result<Tracked> {
        let std = stream.into_std()?;
        let own = std.try_clone()?;
        let id = {
            let mut open = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            open.0 += 1;
            let id = open.0;
            open.1.insert(id, own);
            id
        };
        Ok(Tracked { stream: tokio::net::UnixStream::from_std(std)?, id, open: self.clone() })
    }

    fn forget(&self, id: u64) {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).1.remove(&id);
    }

    /// End every connection, both ways.
    fn cut(&self) {
        let open = std::mem::take(&mut self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).1);
        for stream in open.into_values() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
    }

    #[cfg(test)]
    fn count(&self) -> usize {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).1.len()
    }
}

/// A served connection that drops its duplicate from [`Open`] when the server is done with it.
struct Tracked {
    stream: tokio::net::UnixStream,
    id: u64,
    open: Open,
}

impl Drop for Tracked {
    fn drop(&mut self) {
        self.open.forget(self.id);
    }
}

impl tokio::io::AsyncRead for Tracked {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().stream).poll_read(cx, buf)
    }
}

impl tokio::io::AsyncWrite for Tracked {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.get_mut().stream).poll_write(cx, buf)
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().stream).poll_flush(cx)
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().stream).poll_shutdown(cx)
    }
}

impl tonic::transport::server::Connected for Tracked {
    type ConnectInfo = <tokio::net::UnixStream as tonic::transport::server::Connected>::ConnectInfo;

    fn connect_info(&self) -> Self::ConnectInfo {
        self.stream.connect_info()
    }
}

/// How long [`Running::stop`] waits for a graceful end before it aborts (M m/41794, rule 4): a graceful shutdown waits
/// on every in-flight request and stream, so a held one would wait for ever. Below the static-half check's step bound.
pub const STOP_WITHIN: Duration = Duration::from_secs(10);

/// `Orient`'s hold: while `held` is true it answers nothing; `holding` is told each time one waits.
struct OrientHold {
    held: tokio::sync::watch::Sender<bool>,
    holding: tokio::sync::Notify,
}

impl Running {
    /// A gRPC channel to the fixture's socket: what a bridge's test calls it through.
    ///
    /// # Errors
    /// The socket does not answer.
    pub async fn channel(&self) -> Result<tonic::transport::Channel, tonic::transport::Error> {
        let socket = self.socket.clone();
        tonic::transport::Endpoint::from_static("http://[::]:50051")
            .connect_with_connector(tower::service_fn(move |_: tonic::transport::Uri| {
                let socket = socket.clone();
                async move {
                    Ok::<_, std::io::Error>(hyper_util::rt::TokioIo::new(
                        tokio::net::UnixStream::connect(socket).await?,
                    ))
                }
            }))
            .await
    }
}

impl Running {
    /// Hold (`true`) or let go (`false`) every `Orient` answer: a host's proof of a late orient, with no timer.
    pub fn hold_orient(&self, held: bool) {
        self.orient.held.send_replace(held);
    }

    /// Answered once an `Orient` call is held here. Unbounded: a caller bounds it (rule 4), or a row whose Orient never
    /// reaches the fixture waits out the runner's timeout unnamed. [`Running::orient_held_within`] is the bounded twin.
    pub async fn orient_held(&self) {
        self.orient.holding.notified().await;
    }
}

impl Running {
    /// [`Running::orient_held`] within `within` on `clock`, or an error naming what didn't arrive (B m/33548).
    ///
    /// # Errors
    /// No `Orient` call was held within the bound.
    pub async fn orient_held_within(&self, clock: &Clock, within: Duration) -> Result<(), String> {
        clock
            .timeout(within, self.orient_held())
            .await
            .map_err(|_| format!("no Orient call reached the fixture within {within:?}"))
    }
}

impl Running {
    /// Take the fixture down, as a product's own end does: every connection ended and awaited, so a read on an old
    /// channel fails afterwards. Bounded (M m/41794): past [`STOP_WITHIN`] on its clock, a stream still held open
    /// (a Watch, a held Orient) is cut: every connection is shut down and the server aborted, awaited. True when it
    /// ended gracefully, false when it was cut at the bound. The bound is on the fixture's own clock, so a row that
    /// serves it on a ManualClock advances that clock past STOP_WITHIN, or guards stop() in real time (E m/41889).
    pub async fn stop(mut self) -> bool {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        let mut server = std::mem::replace(&mut self.server, tokio::spawn(async {}));
        if self.clock.timeout(STOP_WITHIN, &mut server).await.is_ok() {
            return true;
        }
        // Past the bound: every connection is cut, not only the accept loop, so false means cut (D m/41885).
        self.open.cut();
        server.abort();
        let _ = server.await;
        false
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // Dropped without stop(): every connection is cut and the accept loop aborted at once, with no graceful end
        // (M m/41794's nit). stop() ends it gracefully first.
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        self.open.cut();
        self.server.abort();
    }
}

/// The instance id every fixture runs as.
pub const INSTANCE_ID: &str = "01fixture";

/// Serve the fixture's `variant` on `<dir>/fixture.sock`, reading time from `clock`.
///
/// # Errors
/// The socket cannot be bound.
pub async fn serve(dir: &Path, clock: Clock, variant: Variant) -> std::io::Result<Running> {
    serve_with(dir, clock, variant, None).await
}

/// [`serve`], with every unary call checked as a product's serve checks it: the `anemnez-principal` token verified
/// for `<contract>@<major>/`[`INSTANCE_ID`] over the request's bytes, against `keys` the proof hands in (a
/// [`TestMinter`]'s, or `Unpublished`), never a swarm read; a refusal answered as [`principal::status`] says it
/// (`no-token`, `not-for-you`, `body-mismatch`, …). So a bridge's proof sees its token reach the product.
///
/// # Errors
/// The socket cannot be bound.
pub async fn serve_verifying(
    dir: &Path,
    clock: Clock,
    variant: Variant,
    keys: Arc<dyn Keys>,
) -> std::io::Result<Running> {
    serve_with(dir, clock, variant, Some(keys)).await
}

async fn serve_with(
    dir: &Path,
    clock: Clock,
    variant: Variant,
    keys: Option<Arc<dyn Keys>>,
) -> std::io::Result<Running> {
    let stop_clock = clock.clone();
    let socket = dir.join("fixture.sock");
    let listener = tokio::net::UnixListener::bind(&socket)?;
    let journal = Journal::new(format!("{INSTANCE_ID}.boot1"), 64, clock.clone());
    let board = Board::new(journal.clone());
    board.set(State::Serving, "");
    let audience = format!("{}@{}/{INSTANCE_ID}", variant.contract(), major(variant.version()));
    let verifying = keys.is_some();
    let verifier = Verifier::new(
        audience,
        clock.clone(),
        keys.unwrap_or_else(|| Arc::new(NoKeysYet)),
        Arc::new(MemoryNonces::new(clock.clone())),
    )
    // Its own methods' fields the caller fills (Wait's member), checked against each call's token as the SDK checks a
    // product's (ergon:M/field-filled).
    .caller_fields(&anemnez_extension::descriptor::check_descriptor(variant.file_descriptor_set()).unwrap_or_default());
    let unary = verifying.then(|| Arc::new(verifier.clone()));
    let orient =
        Arc::new(OrientHold { held: tokio::sync::watch::Sender::new(false), holding: tokio::sync::Notify::new() });
    let fixture = Fixture { journal: journal.clone(), clock, orient: Arc::clone(&orient), verifier: unary };
    // The digest a check reads is taken below tonic's codec, over the bytes as received: Events always, and every
    // unary path when verifying.
    let mut digested = vec![anemnez_extension_serve::journal::EVENTS_METHOD.to_owned()];
    if verifying {
        digested.extend(METHODS.iter().map(|m| path(m)));
    }
    let router = tonic::transport::Server::builder()
        .layer(DigestLayer::for_paths(digested))
        .add_service(pb::fixture_server::FixtureServer::new(fixture))
        .add_service(anemnez_extension_serve::pb::describe_server::DescribeServer::new(Describe::new(
            variant.file_descriptor_set().to_vec(),
        )))
        .add_service(anemnez_extension_serve::pb::health_server::HealthServer::new(board))
        .add_service(anemnez_extension_serve::pb::events_server::EventsServer::new(EventsService::new(
            journal.clone(),
            verifier,
        )));
    // Each accepted connection's own duplicate handle is kept, so a cut reaches it (D m/41885): aborting the server ends
    // only its accept loop, and a connection served on a task of its own goes on answering.
    let open = Open::default();
    let kept = open.clone();
    let incoming =
        tokio_stream::StreamExt::map(tokio_stream::wrappers::UnixListenerStream::new(listener), move |accepted| {
            accepted.and_then(|stream| kept.keep(stream))
        });
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        let shutdown = async move {
            drop(stopped.await);
        };
        let _ = router.serve_with_incoming_shutdown(incoming, shutdown).await;
    });
    Ok(Running {
        open,
        stop: Some(stop),
        clock: stop_clock,
        socket,
        instance_id: INSTANCE_ID.into(),
        contract: variant.contract(),
        version: variant.version(),
        journal,
        orient,
        server,
    })
}

fn major(version: &str) -> &str {
    version.split('.').next().unwrap_or(version)
}

/// Principals are not verified yet (B's slice 3): no key is published, and a stream without a token
/// is admitted under the rollout rule.
struct NoKeysYet;

#[tonic::async_trait]
impl Keys for NoKeysYet {
    async fn record(&self, _issuer: &str) -> Result<KeyRecord, Refusal> {
        Err(Refusal::UnknownKey)
    }

    async fn admit_absent(&self) -> bool {
        true
    }
}

/// What the fixture's `Orient` answers, so a host's orient fan-out is proven against a native face.
pub const ORIENT_NOW: &str = "Twelve items; Recent has the newest five.";

const ITEMS: usize = 12;
const PAGE: usize = 5;

/// A valid 1x1 PNG (one opaque pixel), what `Snapshot` answers in its image-tagged fields.
pub const PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49,
    0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xDF, 0xC0, 0xF0, 0x1F, 0x00, 0x06, 0x80, 0x02, 0x7F, 0x10, 0x4C, 0x1B,
    0xE1, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn item(i: usize) -> pb::Item {
    pb::Item { id: format!("i{i:02}"), name: format!("item {i}") }
}

struct Fixture {
    journal: Journal,
    clock: Clock,
    orient: Arc<OrientHold>,
    /// [`serve_verifying`]'s: every unary call is checked as a product's serve checks it. `None` for [`serve`].
    verifier: Option<Arc<Verifier>>,
}

/// The fixture's methods, each as its full gRPC path: what [`serve_verifying`] digests and checks.
pub(crate) const METHODS: [&str; 9] = ["Items", "Recent", "Get", "Hold", "Run", "Wait", "Snapshot", "Orient", "Ping"];

fn path(method: &str) -> String {
    format!("/{}/{method}", pb::fixture_server::SERVICE_NAME)
}

impl Fixture {
    /// The request as a product admits it: [`Verifier::check_grpc`] (a token-less call only under its keys' rollout
    /// rule), the one path a product's serve takes; each handler answers its refusal as [`principal::status`] says
    /// it. Admits all under [`serve`].
    async fn admit<M>(&self, method: &str, request: &tonic::Request<M>) -> Result<(), Refusal> {
        match &self.verifier {
            None => Ok(()),
            Some(verifier) => verifier.check_grpc(&path(method), request).await.map(drop),
        }
    }
}

/// The reply, with the caller's token's digest in its metadata when it carried one.
fn reply<Req, Rep>(request: &tonic::Request<Req>, message: Rep) -> tonic::Response<Rep> {
    let mut response = tonic::Response::new(message);
    use anemnez_extension_serve::principal::{Carried, carried};
    let token = match carried(request) {
        Carried::Token(token) => Some(token),
        _ => None,
    };
    if let Some(digest) = token.map(Token::digest).and_then(|d| d.parse().ok()) {
        response.metadata_mut().insert(DIGEST_KEY, digest);
    }
    response
}

#[tonic::async_trait]
impl pb::fixture_server::Fixture for Fixture {
    async fn items(
        &self,
        request: tonic::Request<pb::ItemsRequest>,
    ) -> Result<tonic::Response<pb::ItemsReply>, tonic::Status> {
        self.admit("Items", &request).await.map_err(|r| principal::status(&r))?;
        let start: usize = match request.get_ref().cursor.as_str() {
            "" => 0,
            c => c.parse().map_err(|_| tonic::Status::invalid_argument("cursor"))?,
        };
        let end = (start + PAGE).min(ITEMS);
        let next = if end < ITEMS { end.to_string() } else { String::new() };
        let items = (start..end).map(item).collect();
        Ok(reply(&request, pb::ItemsReply { items, next }))
    }

    async fn recent(
        &self,
        request: tonic::Request<pb::RecentRequest>,
    ) -> Result<tonic::Response<pb::RecentReply>, tonic::Status> {
        self.admit("Recent", &request).await.map_err(|r| principal::status(&r))?;
        let items = (ITEMS - 5..ITEMS).rev().map(item).collect();
        Ok(reply(&request, pb::RecentReply { items }))
    }

    async fn get(&self, request: tonic::Request<pb::GetRequest>) -> Result<tonic::Response<pb::Item>, tonic::Status> {
        self.admit("Get", &request).await.map_err(|r| principal::status(&r))?;
        let found = (0..ITEMS).map(item).find(|i| i.id == request.get_ref().id);
        let found = found.ok_or_else(|| tonic::Status::not_found("no such item"))?;
        Ok(reply(&request, found))
    }

    async fn hold(
        &self,
        request: tonic::Request<pb::HoldRequest>,
    ) -> Result<tonic::Response<pb::HoldReply>, tonic::Status> {
        self.admit("Hold", &request).await.map_err(|r| principal::status(&r))?;
        let repo = request.get_ref().repo.clone();
        if repo.is_empty() {
            return Err(tonic::Status::invalid_argument(anemnez_extension::refusal::NO_KEY));
        }
        let cursor = self.journal.publish("held", repo.clone().into_bytes());
        Ok(reply(&request, pb::HoldReply { repo, cursor }))
    }

    async fn run(
        &self,
        request: tonic::Request<pb::RunRequest>,
    ) -> Result<tonic::Response<pb::RunReply>, tonic::Status> {
        self.admit("Run", &request).await.map_err(|r| principal::status(&r))?;
        Ok(reply(&request, pb::RunReply {}))
    }

    async fn wait(
        &self,
        request: tonic::Request<pb::WaitRequest>,
    ) -> Result<tonic::Response<pb::WaitReply>, tonic::Status> {
        self.admit("Wait", &request).await.map_err(|r| principal::status(&r))?;
        let waited_ms = request.get_ref().timeout_ms;
        self.clock.sleep(Duration::from_millis(waited_ms)).await;
        Ok(reply(&request, pb::WaitReply { waited_ms }))
    }

    async fn snapshot(
        &self,
        request: tonic::Request<pb::SnapshotRequest>,
    ) -> Result<tonic::Response<pb::SnapshotReply>, tonic::Status> {
        self.admit("Snapshot", &request).await.map_err(|r| principal::status(&r))?;
        let page_png = PNG_1X1.to_vec();
        let frame_pngs = vec![page_png.clone(), page_png.clone()];
        Ok(reply(&request, pb::SnapshotReply { page_png, frame_pngs, caption: "one pixel".into() }))
    }

    async fn orient(
        &self,
        request: tonic::Request<pb::OrientRequest>,
    ) -> Result<tonic::Response<pb::OrientReply>, tonic::Status> {
        self.admit("Orient", &request).await.map_err(|r| principal::status(&r))?;
        let mut held = self.orient.held.subscribe();
        if *held.borrow_and_update() {
            self.orient.holding.notify_one();
            if let Err(_dropped) = held.wait_for(|held| !held).await {
                // The Running was dropped: the fixture is ending, so the hold ends with it and Orient answers.
            }
        }
        Ok(reply(&request, pb::OrientReply { now: ORIENT_NOW.into() }))
    }

    async fn ping(
        &self,
        request: tonic::Request<pb::PingRequest>,
    ) -> Result<tonic::Response<pb::PingReply>, tonic::Status> {
        self.admit("Ping", &request).await.map_err(|r| principal::status(&r))?;
        Ok(reply(&request, pb::PingReply {}))
    }
}

#[cfg(test)]
mod fixture_tests;
#[cfg(test)]
mod minter_tests;
