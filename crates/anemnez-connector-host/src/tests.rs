//! D's three musts on the one door (m/65073), each by a row against a TLS server on SimNet (SHARED row 36) with a CA
//! of its own: never a live vendor, never a port, never a sleep. Every bound runs on a ManualClock.

use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;

use anemnez_clock::ManualClock;
use anemnez_sim::net::{SimHost, SimNet};
use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

use super::*;

/// How long a row waits for anything that should already be on its way, in real time: a regression goes red by name
/// instead of hanging to nextest's slow-timeout (E's should [every-wait-bounded], m/72100). No product timer reads it.
pub(crate) const PARK: Duration = Duration::from_secs(10);

/// `what`, within [`PARK`] of real time on the row's ManualClock, or a panic naming it. Only for a wait that parks on
/// no timer of its own (a frame, a send, the vendor's script): `run_until` fires every timer it meets, so an open,
/// whose bound is a timer, is never waited on here.
pub(crate) async fn within<T>(clock: &ManualClock, what: &str, wait: impl Future<Output = T>) -> T {
    match clock.run_until(wait, PARK).await {
        Ok((done, fired)) => {
            assert!(fired.is_empty(), "{what}: fired {fired:?}, a timer it should never park on");
            done
        }
        Err(stuck) => panic!("{what}: nothing within {PARK:?} ({stuck:?})"),
    }
}

/// The vendor's name on the simulated network.
pub(crate) const NAME: &str = "api.vendor.test";

/// A CA, and a leaf it signed for `names`.
pub(crate) struct Pki {
    pub(crate) root: CertificateDer<'static>,
    pub(crate) leaf: CertificateDer<'static>,
    pub(crate) key: PrivateKeyDer<'static>,
}

pub(crate) fn pki(names: &[&str]) -> Pki {
    let ca_key = KeyPair::generate().expect("a CA key");
    let mut ca_params = CertificateParams::new(Vec::<String>::new()).expect("CA params");
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let ca = ca_params.self_signed(&ca_key).expect("a CA");
    let leaf_key = KeyPair::generate().expect("a leaf key");
    let leaf_params =
        CertificateParams::new(names.iter().map(|n| (*n).to_string()).collect::<Vec<_>>()).expect("leaf params");
    let leaf = leaf_params.signed_by(&leaf_key, &ca, &ca_key).expect("a leaf");
    Pki {
        root: ca.der().clone(),
        leaf: leaf.der().clone(),
        key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der())),
    }
}

pub(crate) fn roots(of: &Pki) -> RootCertStore {
    let mut store = RootCertStore::empty();
    store.add(of.root.clone()).expect("the CA as a root");
    store
}

/// A dial onto SimNet that records every `host:port` it was asked for.
pub(crate) struct SimDial {
    host: SimHost,
    dialled: Mutex<Vec<String>>,
}

impl SimDial {
    /// The connector's dial on `net`, nothing dialled yet.
    pub(crate) fn on(net: &SimNet) -> SimDial {
        SimDial { host: net.host("connector", "connector"), dialled: Mutex::new(Vec::new()) }
    }

    pub(crate) fn dialled(&self) -> Vec<String> {
        self.dialled.lock().map(|d| d.clone()).unwrap_or_default()
    }
}

impl Dial for SimDial {
    fn dial<'a>(&'a self, host: &'a str, port: u16) -> Dialled<'a> {
        Box::pin(async move {
            let addr = format!("{host}:{port}");
            if let Ok(mut d) = self.dialled.lock() {
                d.push(addr.clone());
            }
            Ok(Box::new(self.host.connect(&addr).await?) as Box<dyn Io>)
        })
    }
}

/// What a row's server says to each request, given its path: the whole response, or empty to never answer.
type Answerer = fn(&str) -> String;

/// What a row's server saw: the connections it accepted and each request's head.
pub(crate) struct Served {
    pub(crate) accepted: Arc<AtomicUsize>,
    heads: Arc<Mutex<Vec<String>>>,
    /// Rung each time a request's head has been read: the request was written, whatever comes after.
    pub(crate) read: Arc<tokio::sync::Notify>,
}

impl Served {
    pub(crate) fn heads(&self) -> Vec<String> {
        self.heads.lock().map(|h| h.clone()).unwrap_or_default()
    }
}

/// A TLS server at `NAME:port` on `net`, answering every request with `answer(path)`.
pub(crate) fn serve(net: &SimNet, port: u16, pki: &Pki, answer: Answerer) -> Served {
    serve_at(net, NAME, port, pki, answer)
}

/// A TLS server at `host:port` on `net`, answering every request with `answer(path)`.
fn serve_at(net: &SimNet, host: &str, port: u16, pki: &Pki, answer: Answerer) -> Served {
    let acceptor = acceptor(pki);
    let server = net.host(&format!("{host}-{port}"), "vendor");
    let mut listener = server.listen(&format!("{host}:{port}")).expect("a listener");
    let accepted = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&accepted);
    let heads = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&heads);
    let read = Arc::new(tokio::sync::Notify::new());
    let rung = Arc::clone(&read);
    tokio::spawn(async move {
        let _server = server;
        while let Ok(stream) = listener.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            let acceptor = acceptor.clone();
            let seen = Arc::clone(&seen);
            let rung = Arc::clone(&rung);
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(stream).await else { return };
                let Some(buf) = read_head(&mut tls).await else { return };
                let head = String::from_utf8_lossy(&buf).to_lowercase();
                if let Ok(mut h) = seen.lock() {
                    h.push(head.clone());
                }
                rung.notify_one();
                let path = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let response = answer(&path);
                if response.is_empty() {
                    // Never answer: hold the connection open.
                    let mut sink = [0_u8; 1024];
                    while matches!(tls.read(&mut sink).await, Ok(n) if n > 0) {}
                } else {
                    let _ = tls.write_all(response.as_bytes()).await;
                    let _ = tls.shutdown().await;
                }
            });
        }
    });
    Served { accepted, heads, read }
}

/// A request's head as a row's server reads it, up to its blank line, or `None` once the client is gone first.
pub(crate) async fn read_head(tls: &mut (impl tokio::io::AsyncRead + Unpin)) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    let mut chunk = [0_u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        match tls.read(&mut chunk).await {
            Ok(0) | Err(_) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    Some(buf)
}

/// A TLS acceptor presenting `pki`'s leaf.
pub(crate) fn acceptor(pki: &Pki) -> TlsAcceptor {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("protocol versions")
        .with_no_client_auth()
        .with_single_cert(vec![pki.leaf.clone()], pki.key.clone_key())
        .expect("a server config");
    TlsAcceptor::from(Arc::new(config))
}

pub(crate) fn ok(body: &str) -> String {
    format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
}

pub(crate) fn redirect(to: &str) -> String {
    format!("HTTP/1.1 302 Found\r\nlocation: {to}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
}

/// A world: the network, a ManualClock, and a client on `listed` ports trusting `trust`.
pub(crate) struct World {
    pub(crate) net: SimNet,
    pub(crate) clock: ManualClock,
    pub(crate) dial: Arc<SimDial>,
    pub(crate) client: Client,
}

pub(crate) fn world(listed: &[u16], trust: &Pki) -> World {
    world_on(&listed.iter().map(|port| (NAME, *port)).collect::<Vec<_>>(), trust)
}

pub(crate) fn world_on(listed: &[(&str, u16)], trust: &Pki) -> World {
    let net = SimNet::new();
    let clock = ManualClock::new();
    let dial = Arc::new(SimDial::on(&net));
    let list = listed.iter().map(|(host, port)| Egress::new(host, "the rows' vendor").on_port(*port)).collect();
    let as_dial: Arc<dyn Dial> = Arc::clone(&dial) as Arc<dyn Dial>;
    let client = Client::with_dial(list, roots(trust), as_dial, clock.clock()).expect("a client");
    World { net, clock, dial, client }
}

/// A world whose client has no fixed list, only the person-granted class (agora's shape), and its one writer.
pub(crate) fn granted_world(trust: &Pki) -> (World, Hosts) {
    let net = SimNet::new();
    let clock = ManualClock::new();
    let dial = Arc::new(SimDial::on(&net));
    let as_dial: Arc<dyn Dial> = Arc::clone(&dial) as Arc<dyn Dial>;
    let class = EgressClass::new(Class::PersonGranted, "remote MCP servers the person grants");
    let (client, hosts) =
        Client::with_dial_classes(Vec::new(), vec![class], roots(trust), as_dial, clock.clock()).expect("a client");
    (World { net, clock, dial, client }, hosts)
}

/// A world whose client lists `NAME` on 443 and declares the operator-configured class bound within atlassian.net
/// (artichoke's and Jira's shape), and its one writer.
pub(crate) fn configured_world(pki: &Pki) -> (World, Hosts) {
    let net = SimNet::new();
    let clock = ManualClock::new();
    let dial = Arc::new(SimDial::on(&net));
    let as_dial: Arc<dyn Dial> = Arc::clone(&dial) as Arc<dyn Dial>;
    let classes = vec![EgressClass::new(Class::OperatorConfigured, "the site's API").within("atlassian.net")];
    let list = vec![Egress::new(NAME, "the rows' vendor")];
    let (client, hosts) = Client::with_dial_classes(list, classes, roots(pki), as_dial, clock.clock()).expect("client");
    (World { net, clock, dial, client }, hosts)
}

/// The loopback addresses a loopback entry is dialled at, as the client names them.
pub(crate) const V4: &str = LOOPBACK_ADDRESSES[0];
pub(crate) const V6: &str = LOOPBACK_ADDRESSES[1];

/// A plain HTTP server at `address`:`port` on `net` (a SimNet name, never the host's own loopback), answering every
/// request `ok(body)`: the instance's own cache.
pub(crate) fn serve_plain(net: &SimNet, address: &str, port: u16, body: &'static str) -> Arc<AtomicUsize> {
    let server = net.host(&format!("self-{address}-{port}"), "self");
    let mut listener = server.listen(&format!("{address}:{port}")).expect("a listener");
    let accepted = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&accepted);
    tokio::spawn(async move {
        let _server = server;
        while let Ok(mut stream) = listener.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                // A TLS hello (its first byte 0x16) is no plain request: closed at once, so a client wrongly speaking
                // TLS here fails by name instead of waiting on a bound the row's clock never passes.
                let mut first = [0_u8; 1];
                if !matches!(stream.read(&mut first).await, Ok(1)) || first[0] == 0x16 {
                    return;
                }
                if read_head(&mut stream).await.is_some() {
                    let _ = stream.write_all(ok(body).as_bytes()).await;
                    let _ = stream.shutdown().await;
                }
            });
        }
    });
    accepted
}

/// `host` on 443, as a person granted it.
pub(crate) fn granted(host: &str) -> RunTime {
    RunTime::new(Class::PersonGranted, Egress::new(host, "the person granted it on its card"))
}

fn get(url: String) -> Request {
    Request {
        method: Method::GET,
        url,
        headers: HeaderMap::new(),
        body: Bytes::new(),
        bound: Duration::from_secs(5),
        max_body: 1 << 16,
        credentials: Vec::new(),
    }
}

/// A request carrying the vendor token and a caller-marked credential header.
fn with_token(url: String) -> Request {
    let mut request = get(url);
    request.headers.insert(http::header::AUTHORIZATION, HeaderValue::from_static("token secret-installation-token"));
    request.headers.insert("x-vendor-key", HeaderValue::from_static("secret-key"));
    request.credentials = vec![http::HeaderName::from_static("x-vendor-key")];
    request
}

/// The second listed host: the vendor's uploads host.
const OTHER: &str = "uploads.vendor.test";

fn url(port: u16, path: &str) -> String {
    format!("https://{NAME}:{port}{path}")
}

/// The answered body, or a panic naming what the wire did instead.
pub(crate) fn answered(outcome: Outcome) -> (StatusCode, Bytes) {
    match outcome {
        Outcome::Answered { status, body, .. } => (status, body),
        other @ (Outcome::AnsweredOverCap { .. }
        | Outcome::Refused(_)
        | Outcome::NotSent { .. }
        | Outcome::Unclear { .. }) => panic!("not answered: {other:?}"),
    }
}

/// The refusal, or a panic naming what the wire did instead.
fn refused(outcome: Outcome) -> Refused {
    match outcome {
        Outcome::Refused(r) => r,
        other @ (Outcome::Answered { .. }
        | Outcome::AnsweredOverCap { .. }
        | Outcome::NotSent { .. }
        | Outcome::Unclear { .. }) => panic!("not refused: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listed_host_is_answered_with_tls_verified_against_its_name() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    serve(&w.net, 443, &pki, |_| ok("hello"));
    let (status, body) = answered(w.client.send(get(url(443, "/"))).await);
    assert_eq!(status, StatusCode::OK);
    assert_eq!(&body[..], b"hello");
}

/// [tls-is-the-host]: a certificate for another name is refused at the handshake, so no request is written.
#[tokio::test(flavor = "multi_thread")]
async fn a_certificate_for_another_name_is_never_answered() {
    let pki = pki(&["not-the-vendor.test"]);
    let w = world(&[443], &pki);
    serve(&w.net, 443, &pki, |_| ok("should never be read"));
    let outcome = w.client.send(get(url(443, "/"))).await;
    assert!(matches!(outcome, Outcome::NotSent { .. }), "{outcome:?}");
}

/// [tls-is-the-host]: a peer no root vouches for is refused at the handshake.
#[tokio::test(flavor = "multi_thread")]
async fn an_untrusted_peer_is_never_answered() {
    let pki = pki(&[NAME]);
    let other = self::pki(&[NAME]);
    let w = world(&[443], &other);
    serve(&w.net, 443, &pki, |_| ok("should never be read"));
    let outcome = w.client.send(get(url(443, "/"))).await;
    assert!(matches!(outcome, Outcome::NotSent { .. }), "{outcome:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unlisted_host_or_port_is_refused_before_any_dial() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let accepted = serve(&w.net, 8443, &pki, |_| ok("never"));
    let refusal = refused(w.client.send(get(url(8443, "/"))).await);
    assert_eq!(refusal, Refused::NotListed { host: NAME.into(), port: 8443 });
    let refusal = refused(w.client.send(get("https://elsewhere.test/".into())).await);
    assert!(matches!(refusal, Refused::NotListed { .. }), "{refusal:?}");
    assert_eq!(accepted.accepted.load(Ordering::SeqCst), 0, "nothing reached the server");
    assert!(w.dial.dialled().is_empty(), "nothing was dialled: {:?}", w.dial.dialled());
}

#[tokio::test(flavor = "multi_thread")]
async fn plain_http_an_ip_literal_and_userinfo_are_refused_by_name() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let send = |u: String| w.client.send(get(u));
    assert!(matches!(refused(send(format!("http://{NAME}/")).await), Refused::NotHttps { .. }));
    assert!(matches!(refused(send("https://192.0.2.1/".into()).await), Refused::IpLiteral { .. }));
    assert!(matches!(refused(send("https://[2001:db8::1]/".into()).await), Refused::IpLiteral { .. }));
    assert_eq!(refused(send(format!("https://u:p@{NAME}/")).await), Refused::Userinfo);
    assert!(matches!(refused(send("not a url".into()).await), Refused::Malformed { .. }), "M's nit");
    assert!(w.dial.dialled().is_empty());
}

/// [no-redirect-off-list]: a redirect to an unlisted port is refused by name, and its target is never dialled.
#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_off_the_list_is_refused_and_never_followed() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let off = serve(&w.net, 8443, &pki, |_| ok("off the list"));
    serve(&w.net, 443, &pki, |_| redirect(&format!("https://{NAME}:8443/")));
    let refusal = refused(w.client.send(get(url(443, "/"))).await);
    assert!(matches!(&refusal, Refused::RedirectOffList { to } if to.contains(":8443")), "{refusal:?}");
    assert_eq!(off.accepted.load(Ordering::SeqCst), 0, "never followed, then checked");
    assert_eq!(w.dial.dialled(), vec![format!("{NAME}:443")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_on_the_list_is_followed() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    serve(&w.net, 443, &pki, |path| if path == "/moved" { redirect("/here") } else { ok("here") });
    let (_, body) = answered(w.client.send(get(url(443, "/moved"))).await);
    assert_eq!(&body[..], b"here");
}

/// D's [credentials-stay-with-their-origin] (m/66141): a redirect to another listed host arrives without the token or
/// any header the caller marked a credential.
#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_to_another_listed_host_drops_the_credentials() {
    let pki = pki(&[NAME, OTHER]);
    let w = world_on(&[(NAME, 443), (OTHER, 443)], &pki);
    let first = serve(&w.net, 443, &pki, |_| redirect(&format!("https://{OTHER}/blob")));
    let second = serve_at(&w.net, OTHER, 443, &pki, |_| ok("blob"));
    answered(w.client.send(with_token(url(443, "/asset"))).await);
    assert!(first.heads()[0].contains("secret-installation-token"), "the origin gets its token");
    let heads = second.heads();
    assert_eq!(heads.len(), 1);
    assert!(!heads[0].contains("authorization"), "no token off its origin: {}", heads[0]);
    assert!(!heads[0].contains("secret-key"), "no marked credential off its origin: {}", heads[0]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_same_origin_redirect_keeps_the_credentials() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let served = serve(&w.net, 443, &pki, |path| if path == "/moved" { redirect("/here") } else { ok("here") });
    answered(w.client.send(with_token(url(443, "/moved"))).await);
    let heads = served.heads();
    assert_eq!(heads.len(), 2);
    assert!(heads[1].contains("secret-installation-token") && heads[1].contains("secret-key"), "{}", heads[1]);
}

/// D's nit [caller-framing-headers]: a caller's framing headers never travel; the client frames each hop itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_303_after_a_post_sends_a_get_with_no_caller_framing() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let served = serve(&w.net, 443, &pki, |path| {
        if path == "/make" {
            "HTTP/1.1 303 See Other\r\nlocation: /made\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".into()
        } else {
            ok("made")
        }
    });
    let mut request = get(url(443, "/make"));
    request.method = Method::POST;
    request.body = Bytes::from_static(b"{}");
    request.headers.insert(http::header::CONTENT_LENGTH, HeaderValue::from_static("999"));
    request.headers.insert(http::header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
    request.headers.insert(http::header::CONNECTION, HeaderValue::from_static("x-smuggle"));
    request.headers.insert(http::header::HOST, HeaderValue::from_static("elsewhere.test"));
    answered(w.client.send(request).await);
    let heads = served.heads();
    assert!(heads[0].contains("content-length: 2"), "the client frames the POST: {}", heads[0]);
    assert!(heads[1].starts_with("get /made"), "{}", heads[1]);
    assert!(!heads[1].contains("content-length: 999") && !heads[1].contains("content-length: 2"), "{}", heads[1]);
    assert!(heads[0].contains("content-type: application/json"), "a POST keeps its type: {}", heads[0]);
    assert!(!heads[1].contains("content-type"), "a GET made from it has none (M's should): {}", heads[1]);
    for head in &heads {
        assert!(!head.contains("x-smuggle") && !head.contains("elsewhere.test"), "no caller framing: {head}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_loop_is_refused_after_its_limit() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    serve(&w.net, 443, &pki, |_| redirect("/again"));
    let refusal = refused(w.client.send(get(url(443, "/"))).await);
    assert!(matches!(refusal, Refused::RedirectUnfollowable { .. }), "{refusal:?}");
    assert_eq!(w.dial.dialled().len(), MAX_REDIRECTS + 1);
}

/// [tls-is-the-host]: an environment proxy is never used; only the listed host is ever dialled.
#[tokio::test(flavor = "multi_thread")]
async fn an_environment_proxy_is_ignored() {
    let proxy = "http://proxy.test:3128";
    // SAFETY: nextest runs each row in its own process, so no other thread reads the environment meanwhile.
    unsafe {
        std::env::set_var("HTTPS_PROXY", proxy);
        std::env::set_var("ALL_PROXY", proxy);
        std::env::set_var("HTTP_PROXY", proxy);
    }
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    serve(&w.net, 443, &pki, |_| ok("direct"));
    answered(w.client.send(get(url(443, "/"))).await);
    assert_eq!(w.dial.dialled(), vec![format!("{NAME}:443")], "only the listed host, never a proxy");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_body_past_its_cap_keeps_the_status_and_drops_the_body() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    serve(&w.net, 443, &pki, |_| ok(&"x".repeat(4096)));
    let mut request = get(url(443, "/"));
    request.max_body = 100;
    let outcome = w.client.send(request).await;
    assert!(matches!(outcome, Outcome::AnsweredOverCap { status: StatusCode::OK, .. }), "{outcome:?}");
}

/// A request written and never answered is Unclear at its bound, on the injected clock: never a hang, never NotSent.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_never_answers_is_unclear_at_the_bound() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let served = serve(&w.net, 443, &pki, |_| String::new());
    // The bound passes only once the server has read the request, by that event: never a race between the
    // handshake and the clock.
    let after_read = async {
        served.read.notified().await;
        w.clock.advance(Duration::from_secs(10)).await
    };
    let (outcome, fired) = tokio::join!(w.client.send(get(url(443, "/"))), after_read);
    assert!(matches!(outcome, Outcome::Unclear { .. }), "a written request unanswered is Unclear: {outcome:?}");
    assert_eq!(fired.len(), 1, "one bound, fired once: {fired:?}");
}

/// A dial that never connects is NotSent at the bound: no request byte was written.
#[tokio::test(flavor = "multi_thread")]
async fn a_dial_that_never_connects_is_not_sent_at_the_bound() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    serve(&w.net, 443, &pki, |_| ok("unreachable"));
    w.net.partition("connector", &format!("{NAME}-443"));
    let (outcome, _) = w
        .clock
        .run_until(w.client.send(get(url(443, "/"))), Duration::from_secs(10))
        .await
        .expect("the bound fires on the clock");
    assert!(matches!(outcome, Outcome::NotSent { .. }), "{outcome:?}");
}

#[test]
fn a_list_entry_egress_check_refuses_never_builds_a_client() {
    let pki = pki(&[NAME]);
    let clock = ManualClock::new();
    let build = |host: &str| {
        let dial: Arc<dyn Dial> = Arc::new(TcpDial);
        Client::with_dial(vec![Egress::new(host, "w")], roots(&pki), dial, clock.clock())
    };
    for bad in ["", "GitHub.com", "*.github.com", "github.com.", "192.0.2.1", "-a.com", "a_b.com"] {
        assert!(matches!(build(bad), Err(BuildError::Malformed { .. })), "{bad:?}");
    }
    assert!(build("api.github.com").is_ok());
    let dial: Arc<dyn Dial> = Arc::new(TcpDial);
    assert!(matches!(Client::with_dial(Vec::new(), roots(&pki), dial, clock.clock()), Err(BuildError::Empty)));
}

/// [a-refusal-names-the-host-only] (D m/92887): a refusal says a URL's scheme, host and port, never its path, query or
/// userinfo, since a vendor's signed redirect or a caller's tokened URL is a working link while it lasts. Red with any
/// refusal holding the whole URL.
#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_names_the_host_never_the_path_query_or_credential() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    serve(&w.net, 443, &pki, |_| {
        redirect(&format!("https://{NAME}:8443/dl/secret-path?X-Amz-Signature=sig-secret#frag"))
    });
    let send = |u: String| w.client.send(get(u));
    let refusals = [
        refused(w.client.send(get(url(443, "/"))).await),
        refused(send(format!("http://{NAME}/hook/token-secret?sig=sig-secret")).await),
        refused(send("https://user:pass-secret@ bad host/x?sig=sig-secret".into()).await),
        refused(send("not a url/path-secret?sig=sig-secret".into()).await),
        // E's must an-unparsed-url-says-nothing-of-itself (m/93681): a credential is often what stops a URL parsing.
        refused(send("https://user-secret:pass-secret/rest@HOST/x".into()).await),
        refused(send("https://user-secret:pass-secret#rest@HOST/x".into()).await),
        refused(send("https://user-secret:pass-secret?rest@HOST/x".into()).await),
        refused(send("https://ho st\\path-secret".into()).await),
        refused(send("token-secret".into()).await),
    ];
    for refusal in &refusals {
        let said = format!("{refusal:?} {}", refusal.fix());
        for secret in ["secret", "frag"] {
            assert!(!said.contains(secret), "{secret} said in {said}");
        }
    }
    assert!(
        matches!(&refusals[0], Refused::RedirectOffList { to } if to == &format!("https://{NAME}:8443")),
        "{:?}",
        refusals[0]
    );
    assert!(
        matches!(&refusals[1], Refused::NotHttps { url } if url == &format!("http://{NAME}:80")),
        "{:?}",
        refusals[1]
    );
}
