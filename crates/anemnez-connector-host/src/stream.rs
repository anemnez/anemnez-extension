//! The stream face (CONNECTOR.md §5a): one WebSocket (RFC 6455) a vendor pushes events over, Slack's Socket Mode
//! first. The handshake and framing are `tokio-tungstenite`'s, over a stream this crate dialled and wrapped in TLS
//! itself, so admission, dialling and TLS stay the one door's and the framing crate dials nothing.
//!
//! - **[a-stream-opens-only-to-a-listed-host]:** `wss` only, its host and port admitted against `[[egress]]` exactly
//!   as a request's are, before the dial. The handshake follows no redirect: a 3xx is refused.
//! - **Bounded opening:** the dial, TLS and the upgrade's answer within the caller's bound on the injected clock, or
//!   [`Opening::NotOpened`] (never written, or answered without an upgrade) or [`Opening::Unclear`] (the upgrade went
//!   out, no answer).
//! - **What it carries:** text frames in and out, each at most `max_frame` bytes ([`Frame::TooLarge`] past it); pings
//!   answered by the face itself, every frame or ping in counted as [`Frame::Progress`]; a close from either side said
//!   as [`Frame::Closed`]. Past opening the face holds no bound of its own: the stream machine's silence bound ends a
//!   quiet stream (rule 4), the host bounds each [`Stream::send`] on its clock, and dropping the stream closes it. A
//!   stream that is over (closed, too large, or its grant revoked) drops its socket at once, so the vendor sees the
//!   connection end then, never only when the caller lets the stream go (E's nit revoked-closes-the-socket).
//!
//! What a frame means (an envelope, a disconnect, a hello) is the vendor's adapter's; when to open, ack or close is the
//! stream machine's (`anemnez_connector::stream`).

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use http::HeaderMap;
use http::header::{
    CONNECTION, CONTENT_LENGTH, HOST, SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_VERSION, TRANSFER_ENCODING, UPGRADE,
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use url::{Host, Url};

use crate::{Client, Io, Refused};

/// One stream to open: `bound` covers the dial, TLS and the upgrade's answer, and nothing after.
#[derive(Clone, Debug)]
pub struct StreamRequest {
    /// A `wss` URL on the list: Slack's is the one `apps.connections.open` hands back, carrying its own ticket.
    pub url: String,
    /// Headers for the upgrade, to this host only (the handshake follows no redirect). The upgrade's own (Host,
    /// Connection, Upgrade, Sec-WebSocket-*) are the face's and never the caller's.
    pub headers: HeaderMap,
    pub bound: Duration,
    /// The most bytes in one frame or message, in either direction.
    pub max_frame: usize,
}

/// What opening did.
#[derive(Debug)]
#[non_exhaustive]
pub enum Opening {
    Open(Stream),
    /// Refused before any byte: a URL off the list, not `wss`, an IP literal; or a 3xx to the upgrade.
    Refused(Refused),
    /// Never opened, and certain of it: no connection, TLS refused, the bound passed before the upgrade was written,
    /// or the upgrade answered with a status other than 101 or a redirect.
    NotOpened {
        why: String,
    },
    /// The upgrade was written and no answer came within the bound, or the exchange broke after it. Nothing is held
    /// either way: the stream, if the vendor opened one, is dropped with this.
    Unclear {
        why: String,
    },
}

/// One thing the stream said.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Frame {
    Text(String),
    /// A ping or pong: the stream is alive (a ping was answered by the face).
    Progress,
    /// A frame or message past `max_frame`: the stream is over.
    TooLarge {
        why: String,
    },
    /// Closed, by either side or by the connection ending: the stream is over, and says so again on every read.
    Closed {
        why: String,
    },
}

/// The framed socket, over this crate's own TLS.
type Socket = WebSocketStream<Flagged<TlsStream<Box<dyn Io>>>>;

/// An open stream. Dropping it closes it.
pub struct Stream {
    /// The socket, until the stream is over: then dropped, closing the connection.
    ws: Option<Box<Socket>>,
    max_frame: usize,
    over: Option<Frame>,
    grant: crate::Grant,
}

impl std::fmt::Debug for Stream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stream").field("max_frame", &self.max_frame).field("over", &self.over).finish_non_exhaustive()
    }
}

impl Stream {
    /// The next thing the stream says. Unbounded by design: the stream machine's silence bound is the bound, and a
    /// host awaits this beside the machine's deadline, never alone. A stream to a run-time host ends `Closed` once its
    /// grant is revoked, whatever the vendor is saying.
    pub async fn next(&mut self) -> Frame {
        if let Some(over) = &self.over {
            return over.clone();
        }
        let Some(ws) = self.ws.as_mut() else {
            return Frame::Closed { why: "the stream is over".into() };
        };
        let frame = tokio::select! {
            biased;
            why = self.grant.revoked() => Frame::Closed { why },
            frame = read(ws, self.max_frame) => frame,
        };
        if matches!(frame, Frame::TooLarge { .. } | Frame::Closed { .. }) {
            self.end(frame.clone());
        }
        frame
    }

    /// Send one text frame. The host bounds it on its clock; a send past `max_frame`, or on a stream that is over,
    /// is refused by name and nothing is written.
    ///
    /// # Errors
    /// Why it wasn't sent, or the stream broke while sending.
    pub async fn send(&mut self, text: String) -> Result<(), String> {
        if let Some(over) = &self.over {
            return Err(format!("the stream is over: {over:?}"));
        }
        if let Err(why) = self.grant.still() {
            let over = Frame::Closed { why };
            self.end(over.clone());
            return Err(format!("the stream is over: {over:?}"));
        }
        if text.len() > self.max_frame {
            return Err(format!("too large: {} bytes, past max_frame {}", text.len(), self.max_frame));
        }
        let Some(ws) = self.ws.as_mut() else { return Err("the stream is over".into()) };
        ws.send(Message::text(text)).await.map_err(|e| format!("the stream broke while sending: {e}"))
    }

    /// The stream is over: said again on every read, and its socket dropped now, so the connection closes.
    fn end(&mut self, over: Frame) {
        self.over = Some(over);
        drop(self.ws.take());
    }
}

/// The next thing the socket says, read until a frame that means something.
async fn read(ws: &mut Socket, max_frame: usize) -> Frame {
    loop {
        break match ws.next().await {
            Some(Ok(Message::Text(text))) => Frame::Text(text.as_str().to_owned()),
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => Frame::Progress,
            Some(Ok(Message::Binary(_))) => Frame::Closed { why: "a binary frame: this face carries text only".into() },
            Some(Ok(Message::Close(Some(close)))) => {
                Frame::Closed { why: format!("closed by the vendor: {} {}", u16::from(close.code), close.reason) }
            }
            Some(Ok(Message::Close(None))) => Frame::Closed { why: "closed by the vendor, with no reason".into() },
            // A raw frame is only ever written, never read: read again.
            Some(Ok(Message::Frame(_))) => continue,
            Some(Err(WsError::Capacity(e))) => Frame::TooLarge { why: format!("{e} (max_frame {})", max_frame) },
            Some(Err(e)) => Frame::Closed { why: format!("the stream broke: {e}") },
            None => Frame::Closed { why: "the connection ended".into() },
        };
    }
}

impl Client {
    /// Open one stream to `request.url`, admitted on the list before the dial, within `request.bound`.
    pub async fn stream(&self, request: StreamRequest) -> Opening {
        let url = match Url::parse(&request.url) {
            Ok(url) => url,
            Err(_) => return Opening::Refused(Refused::Malformed { url: request.url }),
        };
        if let Err(refused) = self.admit(&url, "wss") {
            return Opening::Refused(refused);
        }
        let written = Arc::new(AtomicBool::new(false));
        let bound = request.bound;
        match self.clock.timeout(bound, self.open(url, request, Arc::clone(&written))).await {
            Ok(opening) => opening,
            Err(_) if written.load(Ordering::SeqCst) => {
                Opening::Unclear { why: format!("the upgrade went out and no answer came within {bound:?}") }
            }
            Err(_) => Opening::NotOpened { why: format!("no connection within {bound:?}") },
        }
    }

    async fn open(&self, url: Url, request: StreamRequest, written: Arc<AtomicBool>) -> Opening {
        let (Some(Host::Domain(host)), Some(port)) = (url.host(), url.port_or_known_default()) else {
            return Opening::Refused(Refused::NotWss { url: url.as_str().to_owned() });
        };
        let name = match ServerName::try_from(host.to_owned()) {
            Ok(name) => name,
            Err(e) => return Opening::Refused(Refused::IpLiteral { host: format!("{host}: {e}") }),
        };
        let mut upgrade = match url.as_str().into_client_request() {
            Ok(upgrade) => upgrade,
            Err(e) => return Opening::Refused(Refused::Malformed { url: format!("{url}: {e}") }),
        };
        let theirs =
            [HOST, CONNECTION, UPGRADE, SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_VERSION, CONTENT_LENGTH, TRANSFER_ENCODING];
        for (header, value) in &request.headers {
            if !theirs.contains(header) {
                upgrade.headers_mut().append(header.clone(), value.clone());
            }
        }
        let stream = match self.dial.dial(host, port).await {
            Ok(stream) => stream,
            Err(e) => return Opening::NotOpened { why: format!("dial {host}:{port}: {e}") },
        };
        let tls = match self.tls.connect(name, stream).await {
            Ok(tls) => tls,
            Err(e) => return Opening::NotOpened { why: format!("TLS with {host}: {e}") },
        };
        let config = WebSocketConfig::default()
            .max_frame_size(Some(request.max_frame))
            .max_message_size(Some(request.max_frame));
        let flagged = Flagged { inner: tls, written: Arc::clone(&written) };
        match tokio_tungstenite::client_async_with_config(upgrade, flagged, Some(config)).await {
            Ok((ws, _)) => {
                let grant = self.grant(host, port);
                Opening::Open(Stream { ws: Some(Box::new(ws)), max_frame: request.max_frame, over: None, grant })
            }
            Err(WsError::Http(response)) if response.status().is_redirection() => {
                Opening::Refused(Refused::RedirectUnfollowable {
                    why: format!("the upgrade was answered {}: a stream follows no redirect", response.status()),
                })
            }
            Err(WsError::Http(response)) => {
                Opening::NotOpened { why: format!("the upgrade was answered {}, not 101", response.status()) }
            }
            Err(e) if written.load(Ordering::SeqCst) => {
                Opening::Unclear { why: format!("the upgrade with {host}: {e}") }
            }
            Err(e) => Opening::NotOpened { why: format!("the upgrade with {host}: {e}") },
        }
    }
}

/// A stream that marks when its first byte was written: past TLS, that is the upgrade going out.
struct Flagged<S> {
    inner: S,
    written: Arc<AtomicBool>,
}

impl<S: AsyncRead + Unpin> AsyncRead for Flagged<S> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Flagged<S> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        let polled = Pin::new(&mut self.inner).poll_write(cx, buf);
        if matches!(polled, Poll::Ready(Ok(n)) if n > 0) {
            self.written.store(true, Ordering::SeqCst);
        }
        polled
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
#[path = "stream_tests.rs"]
mod tests;
