//! A one-result reply is held to the caps its descriptor states (CONTRACT.md
//! `#a-one-result-may-carry-a-capped-list`; ergon:M/forge-open-reply-said, J m/88829, E m/88894's second condition):
//! a cap nothing checks is no bound, so the face checks each reply where it is served, below every product handler.
//!
//! - **Only methods that state a cap are read.** [`ReplyCapLayer::of`] reads the descriptor the faces serve; a method
//!   whose reply states no `at_most` passes untouched, never buffered.
//! - **Counted on the wire, never decoded** ([`anemnez_extension::at_most::past`]), so a reply's unknown fields and
//!   layout are its own.
//! - **Past its most is said by name, never cut** ([`REPLY_PAST_AT_MOST`]): INTERNAL with an `unclear` teaching, since
//!   the handler has run and a write may have landed. The caller reads back before it asks again. A reply that can't be
//!   counted (past [`MAX_REPLY`], not whole within [`crate::digest::BODY_WITHIN`], not one uncompressed frame, or not
//!   read as the wire) is the same refusal, never passed as within.
//! - **A reply that is already an error passes as it is**: its status is the handler's own.

use std::collections::HashMap;
use std::sync::Arc;
use std::task::{Context, Poll};

use anemnez_extension::at_most::{CappedField, Past};
use bytes::Bytes;
use http_body_util::{BodyExt, Limited};
use tonic::body::BoxBody;

use crate::digest::{BODY_WITHIN, BodyClock};

/// The name of a reply refused for a list past its cap, or for one that couldn't be counted.
pub const REPLY_PAST_AT_MOST: &str = "reply-past-at-most";

/// The largest reply a capped method's is read whole for: the request's own bound, tonic's default decode limit.
pub const MAX_REPLY: usize = crate::digest::MAX_REQUEST;

/// The layer, innermost on the API plane: each reply of a method whose descriptor states a cap, counted against it.
#[derive(Clone, Debug, Default)]
pub struct ReplyCapLayer {
    caps: Arc<HashMap<String, Vec<CappedField>>>,
    clock: BodyClock,
}

impl ReplyCapLayer {
    /// The caps of every method of `file_descriptor_set` whose reply states one, by gRPC path. A descriptor the
    /// contract's check refuses holds no caps here: it is refused where the faces are built.
    #[must_use]
    pub fn of(file_descriptor_set: &[u8]) -> ReplyCapLayer {
        let (Ok(methods), Ok(capped)) = (
            anemnez_extension::descriptor::check_descriptor(file_descriptor_set),
            anemnez_extension::at_most::capped_fields(file_descriptor_set),
        ) else {
            return ReplyCapLayer::default();
        };
        let caps = methods
            .into_iter()
            .filter(|m| !m.output_at_most.is_empty())
            .map(|m| {
                let of: Vec<CappedField> = capped.iter().filter(|f| f.message == m.output_type).cloned().collect();
                (m.path, of)
            })
            .collect();
        ReplyCapLayer { caps: Arc::new(caps), clock: BodyClock::default() }
    }

    /// Whether `message`, a reply of the method at `path`, is within the caps its descriptor states, as this layer holds
    /// a served reply to them.
    ///
    /// # Errors
    /// [`REPLY_PAST_AT_MOST`].
    pub(crate) fn holds(&self, path: &str, message: &[u8]) -> Result<(), Box<tonic::Status>> {
        let why = self.caps.get(path).and_then(|caps| past(message, caps));
        why.map_or(Ok(()), |why| Err(Box::new(refusal(&why))))
    }

    /// The same, each reply read within [`BODY_WITHIN`] on `clock`.
    #[must_use]
    pub fn reading_on(self, clock: anemnez_clock::Clock) -> ReplyCapLayer {
        ReplyCapLayer { clock: BodyClock(Some(clock)), ..self }
    }
}

impl<S> tower_layer::Layer<S> for ReplyCapLayer {
    type Service = ReplyCapService<S>;

    fn layer(&self, inner: S) -> ReplyCapService<S> {
        ReplyCapService { inner, caps: Arc::clone(&self.caps), clock: self.clock.clone() }
    }
}

/// [`ReplyCapLayer`]'s service.
#[derive(Clone, Debug)]
pub struct ReplyCapService<S> {
    inner: S,
    caps: Arc<HashMap<String, Vec<CappedField>>>,
    clock: BodyClock,
}

type BoxFuture<T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'static>>;

impl<S> tower_service::Service<http::Request<BoxBody>> for ReplyCapService<S>
where
    S: tower_service::Service<http::Request<BoxBody>, Response = http::Response<BoxBody>> + Clone + Send + 'static,
    S::Future: Send + 'static,
    S::Error: Send + 'static,
{
    type Response = http::Response<BoxBody>;
    type Error = S::Error;
    type Future = futures_util::future::Either<S::Future, BoxFuture<Result<http::Response<BoxBody>, S::Error>>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: http::Request<BoxBody>) -> Self::Future {
        use futures_util::future::Either;
        let Some(caps) = self.caps.get(request.uri().path()).cloned() else {
            return Either::Left(self.inner.call(request));
        };
        let reply = self.inner.call(request);
        let clock = self.clock.clone();
        Either::Right(Box::pin(async move { Ok(held(reply.await?, &caps, &clock).await) }))
    }
}

/// `reply`, read whole and passed on as it was when each list is within its cap or it is already an error; otherwise
/// [`REPLY_PAST_AT_MOST`] by name.
async fn held(reply: http::Response<BoxBody>, caps: &[CappedField], clock: &BodyClock) -> http::Response<BoxBody> {
    let (parts, body) = reply.into_parts();
    if parts.headers.get("grpc-status").is_some() {
        return http::Response::from_parts(parts, body);
    }
    let collect = Limited::new(body, MAX_REPLY).collect();
    let collected = match &clock.0 {
        Some(clock) => clock.timeout(BODY_WITHIN, collect).await.ok(),
        None => Some(collect.await),
    };
    let Some(Ok(collected)) = collected else {
        return refused(&format!("the reply wasn't read whole within {BODY_WITHIN:?} and {MAX_REPLY} bytes"));
    };
    let trailers = collected.trailers().cloned();
    let bytes = collected.to_bytes();
    let failed = trailers.as_ref().and_then(|t| t.get("grpc-status")).is_some_and(|s| s.as_bytes() != b"0");
    if !failed {
        // An OK reply that isn't one plain frame (compressed, several, or cut short) can't be counted, so it is held
        // back as one that doesn't read, never passed as within (E m/90146 an-unframed-reply-is-uncounted).
        let Some(message) = crate::digest::one_frame(&bytes) else {
            return refused("it isn't one uncompressed frame, so its lists weren't counted");
        };
        if let Some(why) = past(message, caps) {
            return refused(&why);
        }
    }
    http::Response::from_parts(parts, replayed(bytes, trailers))
}

/// Why `message` is past `caps`, or can't be counted; `None` when each list is within its own.
fn past(message: &[u8], caps: &[CappedField]) -> Option<String> {
    match anemnez_extension::at_most::past(message, caps) {
        Ok(None) => None,
        Ok(Some(Past { field, holds, at_most, .. })) => {
            Some(format!("its `{field}` holds {holds}, past the {at_most} its descriptor states"))
        }
        Err(_) => Some("its bytes don't read as protobuf's wire, so its lists weren't counted".to_owned()),
    }
}

/// `bytes` and `trailers` as a body again, as the handler sent them.
fn replayed(bytes: Bytes, trailers: Option<http::HeaderMap>) -> BoxBody {
    let frames = std::iter::once(http_body::Frame::data(bytes)).chain(trailers.map(http_body::Frame::trailers));
    let stream = futures_util::stream::iter(frames.map(Ok::<_, std::convert::Infallible>));
    tonic::body::boxed(http_body_util::StreamBody::new(stream).map_err(|never| match never {}))
}

/// [`REPLY_PAST_AT_MOST`] as gRPC answers it: INTERNAL, the house-form message, and an `unclear` teaching: the handler
/// ran, so the caller reads back whatever it asked to change before it asks again. The product's to fix.
fn refused(why: &str) -> http::Response<BoxBody> {
    refusal(why).into_http()
}

/// [`REPLY_PAST_AT_MOST`]'s status.
fn refusal(why: &str) -> tonic::Status {
    use anemnez_extension::teaching::{Teaching, Whose, status_details};
    let said = format!("{REPLY_PAST_AT_MOST}: the reply was held back, {why}");
    let expected = "a reply whose lists each hold at most the cap its descriptor states";
    let teaching = Teaching::unclear(REPLY_PAST_AT_MOST, expected, Whose::Operator);
    let details = status_details(tonic::Code::Internal as i32, &said, &teaching);
    tonic::Status::with_details(tonic::Code::Internal, said, Bytes::from(details))
}

#[cfg(test)]
#[path = "reply_cap_tests.rs"]
pub(crate) mod tests;
