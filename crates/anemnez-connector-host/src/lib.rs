//! The one door out (CONNECTOR.md §5; D m/65073). An extension's `[[egress]]` is a signed declaration, enforced here
//! and nowhere else, so every outbound request of a connector product goes through [`Client`]:
//!
//! - **[no-redirect-off-list]:** redirects are this crate's own loop, never a library's. Each hop's URL is admitted
//!   against the list before it is dialled, so a redirect off the list is refused by name, never followed and then
//!   checked.
//! - **[tls-is-the-host]:** https only, to a listed name (never an IP literal), with TLS verified against that name
//!   by rustls. Verification can't be turned off: there is no knob. There is no proxy path at all, so `HTTP_PROXY`,
//!   `HTTPS_PROXY` and `ALL_PROXY` are never read.
//! - **[one-client]:** this crate is the one outbound HTTP client of a connector product (E's standards row flags any
//!   other).
//!
//! The network is a seam ([`Dial`], SHARED row 36): production dials TCP, the proofs dial SimNet. Every bound runs on
//! the injected [`Clock`] (rule 3). What an answer means is the call kernel's (`anemnez_connector::call`). Here an
//! [`Outcome`] only says what the wire did: answered, refused before sending, never sent, or sent and unanswered
//! (Unclear, rule 5).

use std::fmt;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anemnez_clock::Clock;
use bytes::Bytes;
use http::header::{
    AUTHORIZATION, CONNECTION, CONTENT_LENGTH, CONTENT_TYPE, COOKIE, HOST, LOCATION, PROXY_AUTHORIZATION,
    TRANSFER_ENCODING,
};
use http::{HeaderMap, HeaderValue, Method, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{self, ClientConfig, RootCertStore};
use url::{Host, Url};

/// One `[[egress]]` entry: an exact lowercase host and its port.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Egress {
    pub host: String,
    pub port: u16,
}

/// A byte stream to a host: TCP in production, SimNet in the proofs.
pub trait Io: AsyncRead + AsyncWrite + Send + Unpin + 'static {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin + 'static> Io for T {}

/// What a dial gives: a stream, or why not.
pub type Dialled<'a> = Pin<Box<dyn Future<Output = io::Result<Box<dyn Io>>> + Send + 'a>>;

/// The network seam: open a stream to `host:port`.
pub trait Dial: Send + Sync + 'static {
    fn dial<'a>(&'a self, host: &'a str, port: u16) -> Dialled<'a>;
}

/// Production's dial: TCP, the name resolved by the system.
#[derive(Clone, Copy, Debug, Default)]
pub struct TcpDial;

impl Dial for TcpDial {
    fn dial<'a>(&'a self, host: &'a str, port: u16) -> Dialled<'a> {
        Box::pin(async move {
            let stream = tokio::net::TcpStream::connect((host, port)).await?;
            stream.set_nodelay(true)?;
            Ok(Box::new(stream) as Box<dyn Io>)
        })
    }
}

/// A list or a trust store that can't be served, said by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildError {
    /// An empty list: a connector with no egress has nothing to call.
    Empty,
    /// A host that isn't an exact lowercase DNS name (an IP literal, upper case, a wildcard, a trailing dot).
    NotAName { host: String },
    /// The system's trust store gave no root, or the TLS stack wouldn't build.
    Tls { why: String },
}

/// Why a request was refused before anything was sent, or a redirect was refused before it was dialled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not a URL at all.
    Malformed {
        url: String,
    },
    NotHttps {
        url: String,
    },
    IpLiteral {
        host: String,
    },
    /// A URL carrying a user or password: credentials go in headers, never the URL.
    Userinfo,
    NotListed {
        host: String,
        port: u16,
    },
    /// A redirect to a URL off the list: never dialled (D's [no-redirect-off-list]).
    RedirectOffList {
        to: String,
    },
    /// More than [`MAX_REDIRECTS`] hops, or a redirect with no usable `Location`.
    RedirectUnfollowable {
        why: String,
    },
}

impl Refused {
    /// The fix, said with the refusal (rule 15).
    pub fn fix(&self) -> String {
        match self {
            Refused::Malformed { url } => format!("{url:?} doesn't parse as a URL: build it from the binding's base"),
            Refused::NotHttps { .. } => "use an https URL".into(),
            Refused::IpLiteral { .. } => "name the host; an IP literal is never listed".into(),
            Refused::Userinfo => "send credentials in a header, never in the URL".into(),
            Refused::NotListed { host, port } => {
                format!("list {host}:{port} in the product's [[egress]] with a why, a manifest change for review")
            }
            Refused::RedirectOffList { to } => {
                format!("the vendor redirected off the list to {to}: call the listed URL it names, or list it")
            }
            Refused::RedirectUnfollowable { why } => format!("call the final URL directly ({why})"),
        }
    }
}

/// One request: its bound is the whole exchange's, every hop and the body read included (rule 4).
#[derive(Clone, Debug)]
pub struct Request {
    pub method: Method,
    pub url: String,
    pub headers: HeaderMap,
    pub body: Bytes,
    pub bound: Duration,
    /// The most body bytes read; past it the answer is `AnsweredOverCap`.
    pub max_body: usize,
    /// Headers beyond `Authorization`, `Proxy-Authorization` and `Cookie` that carry a credential: all of them stay
    /// with the request's own origin (D's [credentials-stay-with-their-origin]).
    pub credentials: Vec<http::HeaderName>,
}

/// What the wire did.
#[derive(Debug)]
pub enum Outcome {
    Answered {
        status: StatusCode,
        headers: HeaderMap,
        body: Bytes,
    },
    /// Answered, with a body past `max_body`: the status is known, the body isn't kept.
    AnsweredOverCap {
        status: StatusCode,
        headers: HeaderMap,
    },
    Refused(Refused),
    /// Never left: no connection, or TLS refused the peer, before any request byte was written. Safe to retry.
    NotSent {
        why: String,
    },
    /// A request was written and no answer came within the bound, or the exchange broke after it: whether it landed
    /// is read back by value (rule 5), never assumed.
    Unclear {
        why: String,
    },
}

/// The most redirects followed in one request, every one of them on the list.
pub const MAX_REDIRECTS: usize = 5;

/// The one outbound client.
#[derive(Clone)]
pub struct Client {
    list: Arc<[Egress]>,
    tls: TlsConnector,
    dial: Arc<dyn Dial>,
    clock: Clock,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client").field("list", &self.list).finish_non_exhaustive()
    }
}

impl Client {
    /// A client serving exactly `list` over TCP, trusting the system's roots.
    pub fn new(list: Vec<Egress>, clock: Clock) -> Result<Client, BuildError> {
        let loaded = rustls_native_certs::load_native_certs();
        let mut roots = RootCertStore::empty();
        let (added, _) = roots.add_parsable_certificates(loaded.certs);
        if added == 0 {
            return Err(BuildError::Tls { why: format!("no system root: {:?}", loaded.errors) });
        }
        Client::with_dial(list, roots, Arc::new(TcpDial), clock)
    }

    /// A client over `dial`, trusting `roots` only. Verification stays on: a root only names whom to trust.
    pub fn with_dial(
        list: Vec<Egress>,
        roots: RootCertStore,
        dial: Arc<dyn Dial>,
        clock: Clock,
    ) -> Result<Client, BuildError> {
        if list.is_empty() {
            return Err(BuildError::Empty);
        }
        if let Some(bad) = list.iter().find(|entry| !is_exact_name(&entry.host)) {
            return Err(BuildError::NotAName { host: bad.host.clone() });
        }
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| BuildError::Tls { why: e.to_string() })?
            .with_root_certificates(roots)
            .with_no_client_auth();
        Ok(Client { list: list.into(), tls: TlsConnector::from(Arc::new(config)), dial, clock })
    }

    /// The listed hosts, as built.
    pub fn list(&self) -> &[Egress] {
        &self.list
    }

    /// One request, its redirects followed on the list only, all within `request.bound` on the injected clock.
    pub async fn send(&self, request: Request) -> Outcome {
        let url = match Url::parse(&request.url) {
            Ok(url) => url,
            Err(_) => return Outcome::Refused(Refused::Malformed { url: request.url }),
        };
        if let Err(refused) = admit(&self.list, &url) {
            return Outcome::Refused(refused);
        }
        let written = Arc::new(AtomicBool::new(false));
        let bound = request.bound;
        match self.clock.timeout(bound, self.follow(url, request, Arc::clone(&written))).await {
            Ok(outcome) => outcome,
            Err(_) if written.load(Ordering::SeqCst) => Outcome::Unclear { why: format!("no answer within {bound:?}") },
            Err(_) => Outcome::NotSent { why: format!("no connection within {bound:?}") },
        }
    }

    async fn follow(&self, mut url: Url, request: Request, written: Arc<AtomicBool>) -> Outcome {
        let Request { mut method, mut headers, mut body, max_body, credentials, .. } = request;
        // The caller never frames a body: the client sets Content-Length on each hop (D's nit, m/66141).
        // Host and Connection too: the client sets each hop's Host, and a caller never names a hop-by-hop header
        // (M's should, m/66143).
        for framing in [CONTENT_LENGTH, TRANSFER_ENCODING, HOST, CONNECTION] {
            headers.remove(framing);
        }
        let origin = origin_of(&url);
        let mut stripped = false;
        for _ in 0..=MAX_REDIRECTS {
            let answer = match self.hop(&url, &method, &headers, &body, max_body, &written).await {
                Hop::Answer(answer) => answer,
                Hop::Done(outcome) => return outcome,
            };
            if !answer.status.is_redirection() || answer.status == StatusCode::NOT_MODIFIED {
                return answer.into_outcome();
            }
            let next = match answer.headers.get(LOCATION).and_then(|l| l.to_str().ok()).map(|l| url.join(l)) {
                Some(Ok(next)) => next,
                Some(Err(_)) | None => {
                    return Outcome::Refused(Refused::RedirectUnfollowable {
                        why: format!("{} with no usable Location", answer.status),
                    });
                }
            };
            if admit(&self.list, &next).is_err() {
                return Outcome::Refused(Refused::RedirectOffList { to: next.as_str().to_owned() });
            }
            // 301, 302 and 303 turn a write into a GET without a body, as every client does; 307 and 308 keep both.
            if matches!(answer.status, StatusCode::MOVED_PERMANENTLY | StatusCode::FOUND | StatusCode::SEE_OTHER)
                && method != Method::HEAD
            {
                method = Method::GET;
                body = Bytes::new();
                headers.remove(CONTENT_TYPE);
            }
            // D's [credentials-stay-with-their-origin]: a hop to another (host, port) carries no credential, and once
            // stripped they never come back, even if a later hop returns to the origin.
            if !stripped && origin_of(&next) != origin {
                for name in [AUTHORIZATION, PROXY_AUTHORIZATION, COOKIE].iter().chain(credentials.iter()) {
                    headers.remove(name);
                }
                stripped = true;
            }
            url = next;
        }
        Outcome::Refused(Refused::RedirectUnfollowable { why: format!("more than {MAX_REDIRECTS} redirects") })
    }

    /// One exchange with `url`, already admitted.
    async fn hop(
        &self,
        url: &Url,
        method: &Method,
        headers: &HeaderMap,
        body: &Bytes,
        max_body: usize,
        written: &AtomicBool,
    ) -> Hop {
        let (Some(Host::Domain(host)), Some(port)) = (url.host(), url.port_or_known_default()) else {
            return Hop::Done(Outcome::Refused(Refused::NotHttps { url: url.as_str().to_owned() }));
        };
        let name = match ServerName::try_from(host.to_owned()) {
            Ok(name) => name,
            Err(e) => return Hop::Done(Outcome::Refused(Refused::IpLiteral { host: format!("{host}: {e}") })),
        };
        let stream = match self.dial.dial(host, port).await {
            Ok(stream) => stream,
            Err(e) => return Hop::Done(Outcome::NotSent { why: format!("dial {host}:{port}: {e}") }),
        };
        let tls = match self.tls.connect(name, stream).await {
            Ok(tls) => tls,
            Err(e) => return Hop::Done(Outcome::NotSent { why: format!("TLS with {host}: {e}") }),
        };
        let (mut sender, connection) = match hyper::client::conn::http1::handshake(TokioIo::new(tls)).await {
            Ok(pair) => pair,
            Err(e) => return Hop::Done(Outcome::NotSent { why: format!("HTTP with {host}: {e}") }),
        };
        let _driver = Abort(tokio::spawn(connection));
        let mut out = http::Request::builder().method(method.clone()).uri(path_and_query(url));
        if let Some(map) = out.headers_mut() {
            map.extend(headers.iter().map(|(k, v)| (k.clone(), v.clone())));
            let authority = if port == 443 { host.to_owned() } else { format!("{host}:{port}") };
            if let Ok(value) = HeaderValue::from_str(&authority) {
                map.insert(HOST, value);
            }
            if !body.is_empty() || matches!(*method, Method::POST | Method::PUT | Method::PATCH) {
                map.insert(CONTENT_LENGTH, HeaderValue::from(body.len()));
            }
        }
        let out = match out.body(Full::new(body.clone())) {
            Ok(out) => out,
            Err(e) => return Hop::Done(Outcome::Refused(Refused::NotHttps { url: format!("{url}: {e}") })),
        };
        written.store(true, Ordering::SeqCst);
        let response = match sender.send_request(out).await {
            Ok(response) => response,
            Err(e) => return Hop::Done(Outcome::Unclear { why: format!("{host}: {e}") }),
        };
        let (parts, mut incoming) = response.into_parts();
        let mut read = Vec::new();
        while let Some(frame) = incoming.frame().await {
            match frame {
                Ok(frame) => {
                    if let Some(data) = frame.data_ref() {
                        if read.len() + data.len() > max_body {
                            return Hop::Answer(Answer { status: parts.status, headers: parts.headers, body: None });
                        }
                        read.extend_from_slice(data);
                    }
                }
                Err(e) => return Hop::Done(Outcome::Unclear { why: format!("{host}: the body didn't finish: {e}") }),
            }
        }
        Hop::Answer(Answer { status: parts.status, headers: parts.headers, body: Some(read.into()) })
    }
}

/// A hop's answer, its body `None` past the cap.
struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: Option<Bytes>,
}

impl Answer {
    fn into_outcome(self) -> Outcome {
        match self.body {
            Some(body) => Outcome::Answered { status: self.status, headers: self.headers, body },
            None => Outcome::AnsweredOverCap { status: self.status, headers: self.headers },
        }
    }
}

enum Hop {
    Answer(Answer),
    Done(Outcome),
}

/// The connection's task, aborted when the exchange ends or is given up on.
struct Abort(tokio::task::JoinHandle<Result<(), hyper::Error>>);

impl Drop for Abort {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// A URL's origin as this crate compares it: https only, so (host, port).
fn origin_of(url: &Url) -> (Option<String>, Option<u16>) {
    (url.host_str().map(str::to_owned), url.port_or_known_default())
}

fn path_and_query(url: &Url) -> String {
    match url.query() {
        Some(query) => format!("{}?{query}", url.path()),
        None => url.path().to_owned(),
    }
}

/// Whether `url` may be dialled: https, a name (never an IP literal), on the list, no userinfo.
fn admit(list: &[Egress], url: &Url) -> Result<(), Refused> {
    if url.scheme() != "https" {
        return Err(Refused::NotHttps { url: url.as_str().to_owned() });
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Refused::Userinfo);
    }
    let host = match url.host() {
        Some(Host::Domain(name)) => name.to_owned(),
        Some(Host::Ipv4(ip)) => return Err(Refused::IpLiteral { host: ip.to_string() }),
        Some(Host::Ipv6(ip)) => return Err(Refused::IpLiteral { host: ip.to_string() }),
        None => return Err(Refused::NotHttps { url: url.as_str().to_owned() }),
    };
    let port = url.port_or_known_default().unwrap_or(443);
    if list.iter().any(|entry| entry.host == host && entry.port == port) {
        Ok(())
    } else {
        Err(Refused::NotListed { host, port })
    }
}

/// An exact lowercase DNS name: labels of `[a-z0-9-]`, no wildcard, no trailing dot, not all-numeric.
fn is_exact_name(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        && !host.split('.').all(|label| label.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests;
