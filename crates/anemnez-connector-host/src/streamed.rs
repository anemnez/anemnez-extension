//! The streamed-response face (D m/83283 (2); ergon:M/connector-host-streamed-response): one HTTP request whose answer
//! is read as it arrives, an SSE stream or a long poll, through the same one door as [`Client::send`].
//!
//! - **The same door.** The URL is admitted against the list, https only, TLS verified, and redirects are followed on
//!   the list only, credentials kept with their origin: [`Client::send`]'s own path, up to the response's head.
//! - **Bounded opening.** The dial, TLS, the request and the response's head come within `bound` on the injected
//!   clock, or [`Answering::NotSent`] (no byte written) or [`Answering::Unclear`] (written, no head) (rule 5).
//! - **Bounded by progress, never by total time** (rule 4). Past its head, a body may run as long as it keeps saying
//!   something: [`Streaming::next`] answers each chunk as it arrives, and [`Chunk::Silent`] once `silence` passes on
//!   the injected clock with none. A stream that ends, breaks or falls silent is over, and says so again on every read.
//! - **Closed on drain.** [`Streaming::next`] is cancel-safe, so a host awaits it beside its drain signal, and dropping
//!   a [`Streaming`] closes its connection at once. Nothing reads on after its holder lets go.
//!
//! What a chunk means (SSE's `data:` lines, a JSON-RPC message) is the caller's: this face only says what the wire did.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use anemnez_clock::Clock;
use bytes::Bytes;
use http::{HeaderMap, Method, StatusCode};
use http_body_util::BodyExt;
use url::Url;

use crate::{Asked, Client, Failed, Opened, Refused};

/// One request whose answer is read as it arrives.
#[derive(Clone, Debug)]
pub struct StreamedRequest {
    pub method: Method,
    pub url: String,
    pub headers: HeaderMap,
    pub body: Bytes,
    /// Until the response's head: the dial, TLS, every redirect and the head, and nothing after.
    pub bound: Duration,
    /// The longest the body may say nothing before it is over ([`Chunk::Silent`]).
    pub silence: Duration,
    /// Headers beyond `Authorization`, `Proxy-Authorization` and `Cookie` that carry a credential, kept with the
    /// request's own origin across a redirect, as [`crate::Request::credentials`].
    pub credentials: Vec<http::HeaderName>,
}

/// What opening a streamed request did.
#[derive(Debug)]
#[non_exhaustive]
pub enum Answering {
    /// The response's head came: its body is read by [`Streaming::next`].
    Answering(Box<Streaming>),
    Refused(Refused),
    /// Never left, and certain of it: no connection or TLS refused, or the bound passed before a byte was written.
    NotSent {
        why: String,
    },
    /// Written, and no head within the bound, or the exchange broke after it: read back by value (rule 5).
    Unclear {
        why: String,
    },
}

/// One thing a streamed body said.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Chunk {
    /// Bytes as they arrived: a chunk's edges are the wire's, never an event's.
    Data(Bytes),
    /// The body ended whole: over.
    Ended,
    /// Nothing came within `silence`: over, and its connection is closed.
    Silent { why: String },
    /// The connection broke before the body ended: over, whatever was sent is Unclear.
    Broke { why: String },
}

/// A response being read as it arrives. Dropping it closes its connection.
pub struct Streaming {
    opened: Opened,
    clock: Clock,
    silence: Duration,
    over: Option<Chunk>,
    grant: crate::Grant,
}

impl std::fmt::Debug for Streaming {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Streaming")
            .field("status", &self.opened.parts.status)
            .field("host", &self.opened.host)
            .field("silence", &self.silence)
            .field("over", &self.over)
            .finish_non_exhaustive()
    }
}

impl Streaming {
    /// The response's status.
    #[must_use]
    pub fn status(&self) -> StatusCode {
        self.opened.parts.status
    }

    /// The response's headers.
    #[must_use]
    pub fn headers(&self) -> &HeaderMap {
        &self.opened.parts.headers
    }

    /// The next chunk, as it arrives, or why the body is over: at most `silence` after the last thing the body said,
    /// on the injected clock. Cancel-safe: a host awaits it beside its drain signal and drops the stream on drain.
    pub async fn next(&mut self) -> Chunk {
        if let Some(over) = &self.over {
            return over.clone();
        }
        let chunk = loop {
            let read = tokio::select! {
                biased;
                why = self.grant.revoked() => break Chunk::Broke { why },
                read = self.clock.timeout(self.silence, self.opened.body.frame()) => read,
            };
            break match read {
                Ok(Some(Ok(frame))) => match frame.into_data() {
                    Ok(data) if data.is_empty() => continue,
                    Ok(data) => Chunk::Data(data),
                    // Trailers: the body is alive, and ends on the next read.
                    Err(_) => continue,
                },
                Ok(Some(Err(e))) => Chunk::Broke { why: format!("{}: the body broke: {e}", self.opened.host) },
                Ok(None) => Chunk::Ended,
                Err(_) => Chunk::Silent { why: format!("{} said nothing for {:?}", self.opened.host, self.silence) },
            };
        };
        if !matches!(chunk, Chunk::Data(_)) {
            self.over = Some(chunk.clone());
            // Over: its connection closes now, not when the holder drops it.
            self.opened.driver.0.abort();
        }
        chunk
    }
}

impl Client {
    /// Send `request` to its URL, admitted on the list before any dial, its redirects followed on the list only, and
    /// answer once the response's head has come, within `request.bound`. Its body is read by [`Streaming::next`].
    pub async fn streamed(&self, request: StreamedRequest) -> Answering {
        let url = match Url::parse(&request.url) {
            Ok(url) => url,
            Err(_) => return Answering::Refused(Refused::Malformed { url: request.url }),
        };
        if let Err(refused) = self.admit_request(&url) {
            return Answering::Refused(refused);
        }
        let StreamedRequest { method, headers, body, bound, silence, credentials, .. } = request;
        let asked = Asked { method, headers, body: crate::Sent::Whole(body), credentials };
        let head = |written: Arc<AtomicBool>| async move { self.follow(url, asked, &written).await };
        match self.within(bound, head).await {
            Ok(opened) => {
                let grant = self.grant(&opened.host, opened.port);
                Answering::Answering(Box::new(Streaming {
                    opened,
                    clock: self.clock.clone(),
                    silence,
                    over: None,
                    grant,
                }))
            }
            Err(Failed::Refused(refused)) => Answering::Refused(refused),
            Err(Failed::NotSent(why)) => Answering::NotSent { why },
            Err(Failed::Unclear(why)) => Answering::Unclear { why },
        }
    }
}

#[cfg(test)]
#[path = "streamed_tests.rs"]
mod tests;
