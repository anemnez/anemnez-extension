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
use http_body_util::BodyExt;
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{self, ClientConfig, RootCertStore};
use url::{Host, Url};

use anemnez_extension::egress::EGRESS_MALFORMED;
pub use anemnez_extension::egress::{Class, EGRESS_LOOPBACK_HOST, Egress, EgressClass};

pub mod bindings;
pub mod buckets_host;
pub mod call_host;
pub mod calls_log;
pub mod chat;
pub mod decide_host;
mod host;
pub mod idmap_host;
pub mod idmap_log;
pub mod logged;
pub mod owned;
pub mod stream;
pub mod stream_host;
pub mod streamed;
pub mod token;
pub mod watch_host;

pub use stream::{Frame, Opening, Stream, StreamRequest};
pub use streamed::{Answering, Chunk, StreamedRequest, Streaming};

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

/// Where a loopback entry is dialled, in order: the addresses themselves, never `localhost` handed to the resolver, so
/// plain http never leaves the host whatever /etc/hosts says (E's should loopback-is-the-resolvers-word, m/87043).
pub(crate) const LOOPBACK_ADDRESSES: [&str; 2] = ["127.0.0.1", "::1"];

/// A list or a trust store that can't be served, said by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildError {
    /// An empty list and no class: a connector with no egress has nothing to call.
    Empty,
    /// An entry `Egress::check` refuses (a host that isn't an exact lowercase DNS name, port 0, no why), said as it
    /// says it.
    Malformed { why: String },
    /// The system's trust store gave no root, or the TLS stack wouldn't build.
    Tls { why: String },
}

/// Why a request was refused before anything was sent, or a redirect was refused before it was dialled.
/// New refusals come as a minor version and never break a match: match with a fallback arm (D m/72098).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refused {
    /// Not a URL at all: never any of what it said, only its scheme when it is http, https, ws or wss, and why it
    /// didn't parse in the parser's own words ([`unparsed`]).
    Malformed {
        url: String,
    },
    /// Its scheme, host and port only ([`said_origin`]).
    NotHttps {
        url: String,
    },
    /// A stream's URL that isn't `wss` (CONNECTOR.md §5a).
    NotWss {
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
    /// A redirect to a URL off the list: never dialled (D's [no-redirect-off-list]). `to` is its scheme, host and port
    /// alone, the host to list: a vendor's redirect often carries a signed query, a working link while it lasts.
    RedirectOffList {
        to: String,
    },
    /// More than [`MAX_REDIRECTS`] hops, or a redirect with no usable `Location`.
    RedirectUnfollowable {
        why: String,
    },
    /// An upload's file that couldn't be read, before a byte of it was sent (ergon:M/connector-host-file-request-body).
    BodyUnreadable {
        why: String,
    },
}

impl Refused {
    /// The fix, said with the refusal (rule 15).
    pub fn fix(&self) -> String {
        match self {
            Refused::Malformed { url } => format!("the URL doesn't parse ({url}): build it from the binding's base"),
            // The parsed host, never a prefix: `http://localhost.example.com` isn't the loopback host, and no entry
            // admits it (E's nit prefix-names-another-host).
            Refused::NotHttps { url }
                if Url::parse(url)
                    .is_ok_and(|u| u.scheme() == "http" && u.host_str() == Some(EGRESS_LOOPBACK_HOST)) =>
            {
                format!(
                    "use an https URL, or, for the instance's own host, an entry of the product's config saying \
                     loopback = true on {url}'s port"
                )
            }
            Refused::NotHttps { .. } => "use an https URL".into(),
            Refused::NotWss { .. } => "open a stream on a wss URL".into(),
            Refused::IpLiteral { .. } => "name the host; an IP literal is never listed".into(),
            Refused::Userinfo => "send credentials in a header, never in the URL".into(),
            Refused::NotListed { host, port } => {
                format!("list {host}:{port} in the product's [[egress]] with a why, a manifest change for review")
            }
            Refused::RedirectOffList { to } => {
                format!("the vendor redirected off the list to {to}: call the listed URL it names, or list it")
            }
            Refused::RedirectUnfollowable { why } => format!("call the final URL directly ({why})"),
            Refused::BodyUnreadable { why } => format!("upload a file this process can read whole ({why})"),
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

/// One host chosen at run time (contract 28): its class, and its entry (host, port, and the why its grant or config
/// gave, as a card shows it).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RunTime {
    pub class: Class,
    pub entry: Egress,
    /// An operator's loopback entry (D m/83287): [`EGRESS_LOOPBACK_HOST`] on its port, dialled over plain http by a
    /// request, never by a redirect or a stream, and said on Health ([`Hosts::said`]).
    pub loopback: bool,
}

impl RunTime {
    #[must_use]
    pub fn new(class: Class, entry: Egress) -> Self {
        Self { class, entry, loopback: false }
    }

    /// An operator-configured loopback entry: plain http to [`EGRESS_LOOPBACK_HOST`] on `port`, for `why`, as an entry
    /// of the product's own config says `loopback = true`.
    #[must_use]
    pub fn loopback(port: u16, why: &str) -> Self {
        let entry = Egress::new(EGRESS_LOOPBACK_HOST, why).on_port(port);
        Self { class: Class::OperatorConfigured, entry, loopback: true }
    }
}

/// A grant or a configured host the client won't serve, said by name.
pub const EGRESS_CLASS_UNDECLARED: &str = "egress-class-undeclared";

/// The one writer of a client's run-time hosts (ergon:M/egress-person-granted; D m/83283, m/83287): a person's grant
/// (agora, on the consent card's answer) and an operator's reload (artichoke) both set the whole list here, so the
/// list converges to what was granted or configured (rule 13), and every clone of the client reads it at its next
/// request. Not Clone: one writer.
#[derive(Debug)]
pub struct Hosts {
    classes: Arc<[EgressClass]>,
    list: tokio::sync::watch::Sender<Arc<[RunTime]>>,
}

impl Hosts {
    /// The run-time hosts, all of them, replacing what was there: each of a class the manifest declares, each entry
    /// one (`Egress::check`), and each within its class's bound (`EgressClass::admits`). All or none: a set with any
    /// refusal changes nothing.
    ///
    /// # Errors
    /// Every refusal, by name: `egress-class-undeclared`, `egress-malformed`, `egress-out-of-bound`.
    pub fn set(&self, hosts: Vec<RunTime>) -> Result<(), Vec<String>> {
        let mut refused = Vec::new();
        for host in &hosts {
            let Some(class) = self.classes.iter().find(|c| c.class == host.class) else {
                refused.push(format!(
                    "{EGRESS_CLASS_UNDECLARED}: the manifest declares no {} class: declare it in [[egress_class]] with \
                     a why, a manifest change for review",
                    host.class
                ));
                continue;
            };
            // A loopback entry is the instance's own host, not a site: no bound names it, and only an operator
            // configures one (a person grants a remote, never this host).
            let checked = match (host.loopback, host.class) {
                (true, Class::OperatorConfigured) => host.entry.check_loopback(),
                (true, class) => Err(format!(
                    "{EGRESS_MALFORMED}: a {class} host is never loopback; only an operator's config says loopback = \
                     true"
                )),
                (false, _) => host.entry.check().and_then(|()| class.admits(&host.entry.host)),
            };
            if let Err(why) = checked {
                refused.push(why);
            }
        }
        if !refused.is_empty() {
            return Err(refused);
        }
        self.list.send_replace(hosts.into());
        Ok(())
    }

    /// The run-time hosts, as last set.
    #[must_use]
    pub fn now(&self) -> Arc<[RunTime]> {
        Arc::clone(&self.list.borrow())
    }

    /// What the product says on Health of its run-time hosts (D m/83287, m/83328): each declared class, its bound and
    /// how many hosts it has now, and each loopback entry by its port, never a site's name. A reload that adds a host
    /// shows here as its class's count. Pure over the last set.
    #[must_use]
    pub fn said(&self) -> Vec<String> {
        let now = self.now();
        let mut said = Vec::new();
        for class in self.classes.iter() {
            let hosts = now.iter().filter(|r| r.class == class.class && !r.loopback).count();
            let noun = if hosts == 1 { "host" } else { "hosts" };
            said.push(match &class.within {
                Some(bound) => format!("{} within {bound}: {hosts} {noun}", class.class),
                None => format!("{}: {hosts} {noun}", class.class),
            });
            for r in now.iter().filter(|r| r.class == class.class && r.loopback) {
                said.push(format!("{}: loopback http on :{}", class.class, r.entry.port));
            }
        }
        said
    }
}

/// The one outbound client.
#[derive(Clone)]
pub struct Client {
    list: Arc<[Egress]>,
    /// The hosts chosen at run time, as [`Hosts`] last set them: empty for a client built with no class.
    run_time: tokio::sync::watch::Receiver<Arc<[RunTime]>>,
    tls: TlsConnector,
    dial: Arc<dyn Dial>,
    clock: Clock,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("list", &self.list)
            .field("run_time", &*self.run_time.borrow())
            .finish_non_exhaustive()
    }
}

impl Client {
    /// A client serving exactly `list` over TCP, trusting the system's roots.
    pub fn new(list: Vec<Egress>, clock: Clock) -> Result<Client, BuildError> {
        Client::with_dial(list, system_roots()?, Arc::new(TcpDial), clock)
    }

    /// A client over `dial`, trusting `roots` only. Verification stays on: a root only names whom to trust.
    pub fn with_dial(
        list: Vec<Egress>,
        roots: RootCertStore,
        dial: Arc<dyn Dial>,
        clock: Clock,
    ) -> Result<Client, BuildError> {
        Client::with_dial_classes(list, Vec::new(), roots, dial, clock).map(|(client, _)| client)
    }

    /// A client serving `list` and the hosts of `classes` chosen at run time (contract 28), over TCP, trusting the
    /// system's roots, and the one writer of those hosts ([`Hosts`]). The run-time list starts empty.
    pub fn with_classes(
        list: Vec<Egress>,
        classes: Vec<EgressClass>,
        clock: Clock,
    ) -> Result<(Client, Hosts), BuildError> {
        Client::with_dial_classes(list, classes, system_roots()?, Arc::new(TcpDial), clock)
    }

    /// [`Client::with_classes`] over `dial`, trusting `roots` only.
    pub fn with_dial_classes(
        list: Vec<Egress>,
        classes: Vec<EgressClass>,
        roots: RootCertStore,
        dial: Arc<dyn Dial>,
        clock: Clock,
    ) -> Result<(Client, Hosts), BuildError> {
        if list.is_empty() && classes.is_empty() {
            return Err(BuildError::Empty);
        }
        for entry in &list {
            entry.check().map_err(|why| BuildError::Malformed { why })?;
        }
        for class in &classes {
            class.check().map_err(|why| BuildError::Malformed { why })?;
        }
        let (writer, run_time) = tokio::sync::watch::channel(Arc::<[RunTime]>::from(Vec::new()));
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| BuildError::Tls { why: e.to_string() })?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let client = Client { list: list.into(), run_time, tls: TlsConnector::from(Arc::new(config)), dial, clock };
        Ok((client, Hosts { classes: classes.into(), list: writer }))
    }

    /// The listed hosts, as built.
    pub fn list(&self) -> &[Egress] {
        &self.list
    }

    /// The hosts chosen at run time, as [`Hosts`] last set them.
    #[must_use]
    pub fn run_time(&self) -> Arc<[RunTime]> {
        Arc::clone(&self.run_time.borrow())
    }

    /// What an open stream to `host:port` rides on: nothing for a host the manifest lists, which no set can revoke, and
    /// the run-time grant otherwise, watched for as long as the stream is open (J's should revoke-reaches-open-streams).
    pub(crate) fn grant(&self, host: &str, port: u16) -> Grant {
        if self.list.iter().any(|entry| entry.host == host && entry.port == port) {
            return Grant { held: None };
        }
        Grant { held: Some((self.run_time.clone(), host.to_owned(), port)) }
    }

    /// Whether `url` may be dialled: on the manifest's list or the run-time one, as each request, redirect and stream
    /// reads it now.
    fn admit(&self, url: &Url, scheme: &str) -> Result<(), Refused> {
        let run_time = self.run_time.borrow();
        let remote = run_time.iter().filter(|r| !r.loopback).map(|r| &r.entry);
        admit(self.list.iter().chain(remote), url, scheme)
    }

    /// Whether a request's first `url` may be dialled: https as [`Client::admit`] reads it, or plain http to an
    /// operator's loopback entry on its port. Only a request's own URL: a redirect is read by [`Client::admit`] alone,
    /// so loopback is never reached through one.
    pub(crate) fn admit_request(&self, url: &Url) -> Result<(), Refused> {
        if url.scheme() != "http" {
            return self.admit(url, "https");
        }
        let run_time = self.run_time.borrow();
        let loopback = run_time.iter().filter(|r| r.loopback).map(|r| &r.entry);
        match admit(loopback, url, "http") {
            Ok(()) => Ok(()),
            Err(Refused::NotListed { .. }) => Err(Refused::NotHttps { url: said_origin(url) }),
            Err(refused) => Err(refused),
        }
    }

    /// One request, its redirects followed on the list only, all within `request.bound` on the injected clock.
    pub async fn send(&self, request: Request) -> Outcome {
        let url = match Url::parse(&request.url) {
            Ok(url) => url,
            Err(why) => return Outcome::Refused(Refused::Malformed { url: unparsed(&request.url, why) }),
        };
        if let Err(refused) = self.admit_request(&url) {
            return Outcome::Refused(refused);
        }
        let Request { method, headers, body, bound, max_body, credentials, .. } = request;
        let asked = Asked { method, headers, body: Sent::Whole(body), credentials };
        let whole = |written: Arc<AtomicBool>| async move {
            let opened = self.follow(url, asked, &written).await?;
            Ok(opened.read_whole(max_body).await)
        };
        match self.within(bound, whole).await {
            Ok(outcome) => outcome,
            Err(failed) => failed.into(),
        }
    }

    /// `work` within `bound` on the injected clock, handed the flag its first request byte sets: past the bound it is
    /// Unclear once a byte was written, else NotSent (rule 5). The one bound of [`Client::send`] and of a streamed
    /// request's opening.
    async fn within<T, F>(&self, bound: Duration, work: impl FnOnce(Arc<AtomicBool>) -> F) -> Result<T, Failed>
    where
        F: Future<Output = Result<T, Failed>>,
    {
        let written = Arc::new(AtomicBool::new(false));
        match self.clock.timeout(bound, work(Arc::clone(&written))).await {
            Ok(done) => done,
            Err(_) if written.load(Ordering::SeqCst) => Err(Failed::Unclear(format!("no answer within {bound:?}"))),
            Err(_) => Err(Failed::NotSent(format!("no connection within {bound:?}"))),
        }
    }

    /// `asked` sent to `url`, already admitted, its redirects followed on the list only: the last hop's response, its
    /// head read and its body not yet.
    async fn follow(&self, mut url: Url, asked: Asked, written: &AtomicBool) -> Result<Opened, Failed> {
        let Asked { mut method, mut headers, mut body, credentials } = asked;
        // The caller never frames a body: the client sets Content-Length on each hop (D's nit, m/66141).
        // Host and Connection too: the client sets each hop's Host, and a caller never names a hop-by-hop header
        // (M's should, m/66143).
        for framing in [CONTENT_LENGTH, TRANSFER_ENCODING, HOST, CONNECTION] {
            headers.remove(framing);
        }
        let origin = origin_of(&url);
        let mut stripped = false;
        for _ in 0..=MAX_REDIRECTS {
            let opened = self.hop(&url, &method, &headers, &body, written).await?;
            let status = opened.parts.status;
            if !status.is_redirection() || status == StatusCode::NOT_MODIFIED {
                return Ok(opened);
            }
            // A redirect's body is never read: its connection closes as it drops.
            let next = match opened.parts.headers.get(LOCATION).and_then(|l| l.to_str().ok()).map(|l| url.join(l)) {
                Some(Ok(next)) => next,
                Some(Err(_)) | None => {
                    return Err(Failed::Refused(Refused::RedirectUnfollowable {
                        why: format!("{status} with no usable Location"),
                    }));
                }
            };
            drop(opened);
            if self.admit(&next, "https").is_err() {
                return Err(Failed::Refused(Refused::RedirectOffList { to: said_origin(&next) }));
            }
            // 301, 302 and 303 turn a write into a GET without a body, as every client does; 307 and 308 keep both.
            if matches!(status, StatusCode::MOVED_PERMANENTLY | StatusCode::FOUND | StatusCode::SEE_OTHER)
                && method != Method::HEAD
            {
                method = Method::GET;
                body = Sent::Whole(Bytes::new());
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
        Err(Failed::Refused(Refused::RedirectUnfollowable { why: format!("more than {MAX_REDIRECTS} redirects") }))
    }

    /// A loopback entry's `port`, dialled at each of [`LOOPBACK_ADDRESSES`] in turn: the first that answers, or every
    /// refusal, each with its address (E's nit first-refusal-lost: 127.0.0.1's is usually the one that matters).
    async fn dial_loopback(&self, port: u16) -> io::Result<Box<dyn Io>> {
        let mut refused = Vec::new();
        for address in LOOPBACK_ADDRESSES {
            match self.dial.dial(address, port).await {
                Ok(stream) => return Ok(stream),
                Err(e) => refused.push(format!("{address}: {e}")),
            }
        }
        Err(io::Error::new(io::ErrorKind::ConnectionRefused, refused.join("; ")))
    }

    /// One exchange with `url`, already admitted: its response's head, its body still to read.
    async fn hop(
        &self,
        url: &Url,
        method: &Method,
        headers: &HeaderMap,
        body: &Sent,
        written: &AtomicBool,
    ) -> Result<Opened, Failed> {
        let (Some(Host::Domain(host)), Some(port)) = (url.host(), url.port_or_known_default()) else {
            return Err(Failed::Refused(Refused::NotHttps { url: said_origin(url) }));
        };
        let name = match ServerName::try_from(host.to_owned()) {
            Ok(name) => name,
            Err(e) => return Err(Failed::Refused(Refused::IpLiteral { host: format!("{host}: {e}") })),
        };
        // A file is opened afresh for each hop, before anything is dialled: one this process can't read (absent, a
        // directory, no permission) is refused with nothing dialled, and a 307 or 308 sends it again from its start
        // (E's must unreadable-is-dialled, m/87245).
        let sending = match body.open().await {
            Ok(sending) => sending,
            Err(why) => return Err(Failed::Refused(Refused::BodyUnreadable { why })),
        };
        let plain = url.scheme() == "http";
        let dialled = if plain { self.dial_loopback(port).await } else { self.dial.dial(host, port).await };
        let stream = match dialled {
            Ok(stream) => stream,
            Err(e) => return Err(Failed::NotSent(format!("dial {host}:{port}: {e}"))),
        };
        // Plain only for a loopback entry, which admit_request alone lets through: every other hop is TLS.
        let io: Box<dyn Io> = if plain {
            stream
        } else {
            match self.tls.connect(name, stream).await {
                Ok(tls) => Box::new(tls),
                Err(e) => return Err(Failed::NotSent(format!("TLS with {host}: {e}"))),
            }
        };
        let (mut sender, connection) = match hyper::client::conn::http1::handshake(TokioIo::new(io)).await {
            Ok(pair) => pair,
            Err(e) => return Err(Failed::NotSent(format!("HTTP with {host}: {e}"))),
        };
        let driver = Abort(tokio::spawn(connection));
        let mut out = http::Request::builder().method(method.clone()).uri(path_and_query(url));
        if let Some(map) = out.headers_mut() {
            map.extend(headers.iter().map(|(k, v)| (k.clone(), v.clone())));
            let authority =
                if Some(port) == default_port(url.scheme()) { host.to_owned() } else { format!("{host}:{port}") };
            if let Ok(value) = HeaderValue::from_str(&authority) {
                map.insert(HOST, value);
            }
            if body.length() > 0 || matches!(*method, Method::POST | Method::PUT | Method::PATCH) {
                map.insert(CONTENT_LENGTH, HeaderValue::from(body.length()));
            }
        }
        let out = match out.body(sending) {
            Ok(out) => out,
            Err(e) => return Err(Failed::Refused(Refused::NotHttps { url: format!("{}: {e}", said_origin(url)) })),
        };
        written.store(true, Ordering::SeqCst);
        let response = match sender.send_request(out).await {
            Ok(response) => response,
            Err(e) => return Err(Failed::Unclear(format!("{host}: {e}"))),
        };
        let (parts, body) = response.into_parts();
        Ok(Opened { parts, body, driver, host: host.to_owned(), port })
    }
}

/// Why a request has no answer: an [`Outcome`] but an answer, kept small since it rides every `Result` of the path.
enum Failed {
    Refused(Refused),
    NotSent(String),
    Unclear(String),
}

impl From<Failed> for Outcome {
    fn from(failed: Failed) -> Outcome {
        match failed {
            Failed::Refused(refused) => Outcome::Refused(refused),
            Failed::NotSent(why) => Outcome::NotSent { why },
            Failed::Unclear(why) => Outcome::Unclear { why },
        }
    }
}

/// What a request asks, its URL apart: the same for a whole answer and a streamed one.
struct Asked {
    method: Method,
    headers: HeaderMap,
    body: Sent,
    credentials: Vec<http::HeaderName>,
}

/// A response whose head is read and whose body isn't yet, its connection held open by `driver` until it drops.
struct Opened {
    parts: http::response::Parts,
    body: hyper::body::Incoming,
    driver: Abort,
    host: String,
    port: u16,
}

impl Opened {
    /// The body read whole, at most `max_body` bytes: [`Client::send`]'s answer.
    async fn read_whole(mut self, max_body: usize) -> Outcome {
        let mut read = Vec::new();
        while let Some(frame) = self.body.frame().await {
            match frame {
                Ok(frame) => {
                    if let Some(data) = frame.data_ref() {
                        if read.len() + data.len() > max_body {
                            return Outcome::AnsweredOverCap { status: self.parts.status, headers: self.parts.headers };
                        }
                        read.extend_from_slice(data);
                    }
                }
                Err(e) => return Outcome::Unclear { why: format!("{}: the body didn't finish: {e}", self.host) },
            }
        }
        Outcome::Answered { status: self.parts.status, headers: self.parts.headers, body: read.into() }
    }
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

/// The grant an open stream rides on: a person withdrawing consent, or an operator's reload dropping a host, ends every
/// stream open to it at its next read, never only the next one opened.
pub(crate) struct Grant {
    held: Option<(Granted, String, u16)>,
}

/// The run-time list as every clone reads it.
type Granted = tokio::sync::watch::Receiver<Arc<[RunTime]>>;

impl Grant {
    /// Whether the host is still granted now: always, for a listed one.
    pub(crate) fn still(&self) -> Result<(), String> {
        match &self.held {
            Some((run_time, host, port)) if !granted(&run_time.borrow(), host, *port) => Err(revoked(host, *port)),
            Some(_) | None => Ok(()),
        }
    }

    /// Answers once the host is no longer granted, and never for a listed one, or once the writer is gone (the list
    /// stays as last set). Cancel-safe: a stream awaits it beside its read.
    pub(crate) async fn revoked(&mut self) -> String {
        let Some((run_time, host, port)) = &mut self.held else {
            return std::future::pending().await;
        };
        loop {
            if !granted(&run_time.borrow_and_update(), host, *port) {
                return revoked(host, *port);
            }
            if run_time.changed().await.is_err() {
                return std::future::pending().await;
            }
        }
    }
}

fn granted(run_time: &[RunTime], host: &str, port: u16) -> bool {
    run_time.iter().any(|r| r.entry.host == host && r.entry.port == port)
}

fn revoked(host: &str, port: u16) -> String {
    format!("{host}:{port} is no longer granted: the stream ends; open another once it is granted again")
}

/// The system's trust roots, or why there are none.
fn system_roots() -> Result<RootCertStore, BuildError> {
    let loaded = rustls_native_certs::load_native_certs();
    let mut roots = RootCertStore::empty();
    let (added, _) = roots.add_parsable_certificates(loaded.certs);
    if added == 0 {
        return Err(BuildError::Tls { why: format!("no system root: {:?}", loaded.errors) });
    }
    Ok(roots)
}

fn path_and_query(url: &Url) -> String {
    match url.query() {
        Some(query) => format!("{}?{query}", url.path()),
        None => url.path().to_owned(),
    }
}

/// The port a URL of `scheme` means when it names none.
fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "https" => Some(443),
        "http" => Some(80),
        _ => None,
    }
}

/// What a refusal may say of a URL: its scheme, host and port, never its path, query, fragment or userinfo (D m/92887
/// [a-refusal-names-the-host-only]). A vendor's redirect, or a caller's webhook, carries a signed query or a token in
/// its path, a working link while it lasts, and a refusal reaches logs, Health and callers.
fn said_origin(url: &Url) -> String {
    match origin_of(url) {
        (Some(host), Some(port)) => format!("{}://{host}:{port}", url.scheme()),
        (Some(host), None) => format!("{}://{host}", url.scheme()),
        (None, _) => format!("{}:", url.scheme()),
    }
}

/// What a refusal may say of a string that didn't parse as a URL: nothing of the string itself, since a credential is
/// often what stopped it parsing (a `/`, `#` or `?` in a password ends what any cut would take for the authority), and no
/// cut is safe on a string with no known grammar (E's must an-unparsed-url-says-nothing-of-itself, m/93681). Only its
/// scheme, when it is exactly one this client dials or a stream's, and the parser's own words for why, which carry no input.
fn unparsed(said: &str, why: url::ParseError) -> String {
    match said.split_once("://").map(|(scheme, _)| scheme) {
        Some(scheme @ ("http" | "https" | "ws" | "wss")) => format!("{scheme}: {why}"),
        _ => why.to_string(),
    }
}

/// Whether `url` may be dialled: `scheme` (https for a request, wss for a stream), a name (never an IP literal), on
/// the list, no userinfo.
fn admit<'a>(mut list: impl Iterator<Item = &'a Egress>, url: &Url, scheme: &str) -> Result<(), Refused> {
    if url.scheme() != scheme {
        return Err(if scheme == "wss" {
            Refused::NotWss { url: said_origin(url) }
        } else {
            Refused::NotHttps { url: said_origin(url) }
        });
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Refused::Userinfo);
    }
    let host = match url.host() {
        Some(Host::Domain(name)) => name.to_owned(),
        Some(Host::Ipv4(ip)) => return Err(Refused::IpLiteral { host: ip.to_string() }),
        Some(Host::Ipv6(ip)) => return Err(Refused::IpLiteral { host: ip.to_string() }),
        None => return Err(Refused::NotHttps { url: said_origin(url) }),
    };
    let port = url.port_or_known_default().unwrap_or(443);
    if list.any(|entry| entry.host == host && entry.port == port) {
        Ok(())
    } else {
        Err(Refused::NotListed { host, port })
    }
}

mod upload;
use upload::Sent;
pub use upload::{Range as UploadRange, UPLOAD_ANSWER_MAX, UPLOAD_FRAME, Upload};

/// The door's test face: a fake vendor reached through the real client (feature `testing`, dev-dependency only).
#[cfg(any(test, feature = "testing"))]
pub mod testing;

#[cfg(test)]
mod testing_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "run_time_tests.rs"]
mod run_time_tests;
