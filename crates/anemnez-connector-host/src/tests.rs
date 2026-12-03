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

/// The vendor's name on the simulated network.
const NAME: &str = "api.vendor.test";

/// A CA, and a leaf it signed for `names`.
struct Pki {
    root: CertificateDer<'static>,
    leaf: CertificateDer<'static>,
    key: PrivateKeyDer<'static>,
}

fn pki(names: &[&str]) -> Pki {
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

fn roots(of: &Pki) -> RootCertStore {
    let mut store = RootCertStore::empty();
    store.add(of.root.clone()).expect("the CA as a root");
    store
}

/// A dial onto SimNet that records every `host:port` it was asked for.
struct SimDial {
    host: SimHost,
    dialled: Mutex<Vec<String>>,
}

impl SimDial {
    fn dialled(&self) -> Vec<String> {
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

/// A TLS server at `NAME:port` on `net`, answering every request with `answer(path)`; it counts what it accepts.
fn serve(net: &SimNet, port: u16, pki: &Pki, answer: Answerer) -> Arc<AtomicUsize> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("protocol versions")
        .with_no_client_auth()
        .with_single_cert(vec![pki.leaf.clone()], pki.key.clone_key())
        .expect("a server config");
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let server = net.host(&format!("vendor-{port}"), "vendor");
    let mut listener = server.listen(&format!("{NAME}:{port}")).expect("a listener");
    let accepted = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&accepted);
    tokio::spawn(async move {
        let _server = server;
        while let Ok(stream) = listener.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(stream).await else { return };
                let mut buf = Vec::new();
                let mut chunk = [0_u8; 1024];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match tls.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&buf);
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
    accepted
}

fn ok(body: &str) -> String {
    format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
}

fn redirect(to: &str) -> String {
    format!("HTTP/1.1 302 Found\r\nlocation: {to}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
}

/// A world: the network, a ManualClock, and a client on `listed` ports trusting `trust`.
struct World {
    net: SimNet,
    clock: ManualClock,
    dial: Arc<SimDial>,
    client: Client,
}

fn world(listed: &[u16], trust: &Pki) -> World {
    let net = SimNet::new();
    let clock = ManualClock::new();
    let dial = Arc::new(SimDial { host: net.host("connector", "connector"), dialled: Mutex::new(Vec::new()) });
    let list = listed.iter().map(|port| Egress { host: NAME.into(), port: *port }).collect();
    let as_dial: Arc<dyn Dial> = Arc::clone(&dial) as Arc<dyn Dial>;
    let client = Client::with_dial(list, roots(trust), as_dial, clock.clock()).expect("a client");
    World { net, clock, dial, client }
}

fn get(url: String) -> Request {
    Request {
        method: Method::GET,
        url,
        headers: HeaderMap::new(),
        body: Bytes::new(),
        bound: Duration::from_secs(5),
        max_body: 1 << 16,
    }
}

fn url(port: u16, path: &str) -> String {
    format!("https://{NAME}:{port}{path}")
}

/// The answered body, or a panic naming what the wire did instead.
fn answered(outcome: Outcome) -> (StatusCode, Bytes) {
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
    assert_eq!(accepted.load(Ordering::SeqCst), 0, "nothing reached the server");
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
    assert_eq!(off.load(Ordering::SeqCst), 0, "never followed, then checked");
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
    serve(&w.net, 443, &pki, |_| String::new());
    let (outcome, fired) = w
        .clock
        .run_until(w.client.send(get(url(443, "/"))), Duration::from_secs(10))
        .await
        .expect("the bound fires on the clock");
    assert!(matches!(outcome, Outcome::Unclear { .. }), "a written request unanswered is Unclear: {outcome:?}");
    assert_eq!(fired.len(), 1, "one bound, fired once: {fired:?}");
}

/// A dial that never connects is NotSent at the bound: no request byte was written.
#[tokio::test(flavor = "multi_thread")]
async fn a_dial_that_never_connects_is_not_sent_at_the_bound() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    serve(&w.net, 443, &pki, |_| ok("unreachable"));
    w.net.partition("connector", "vendor-443");
    let (outcome, _) = w
        .clock
        .run_until(w.client.send(get(url(443, "/"))), Duration::from_secs(10))
        .await
        .expect("the bound fires on the clock");
    assert!(matches!(outcome, Outcome::NotSent { .. }), "{outcome:?}");
}

#[test]
fn a_list_entry_must_be_an_exact_lowercase_name() {
    let pki = pki(&[NAME]);
    let clock = ManualClock::new();
    let build = |host: &str| {
        let dial: Arc<dyn Dial> = Arc::new(TcpDial);
        Client::with_dial(vec![Egress { host: host.into(), port: 443 }], roots(&pki), dial, clock.clock())
    };
    for bad in ["", "GitHub.com", "*.github.com", "github.com.", "192.0.2.1", "-a.com", "a_b.com"] {
        assert!(matches!(build(bad), Err(BuildError::NotAName { .. })), "{bad:?}");
    }
    assert!(build("api.github.com").is_ok());
    let dial: Arc<dyn Dial> = Arc::new(TcpDial);
    assert!(matches!(Client::with_dial(Vec::new(), roots(&pki), dial, clock.clock()), Err(BuildError::Empty)));
}
