//! A product's events, read through the contract's `Events/Call` (CONTRACT.md
//! `#a-products-events-are-read-through-one-call`): the one face's async Call over a product's socket, so
//! a consumer reads with `hydramq_events::wire::AsyncRemote::new(EventsCall::new(channel, clock))` and
//! writes nothing of its own. The bound is held on the injected clock; nothing here blocks or reads the
//! system's time.

use std::time::Duration;

use anemnez_clock::Clock;
use anemnez_extension::describe::{CallReply, CallRequest, WatchFrame, WatchRequest};
use anemnez_extension::refusal::{END_METADATA_KEY, EVENTS_CALL_UNSERVED, WATCH_RENEW, WATCH_UNSERVED};
use anemnez_extension::teaching::{InDetails, Outcome, Recovery, teaching_in};
use hydramq_events::EventsError;
use hydramq_events::wire::Pulled;
use prost::Message;

/// The method path the face's bytes ride.
pub const CALL_PATH: &str = "/anemnez.extension.v1.Events/Call";

/// The method path a watch's frames ride.
pub const WATCH_PATH: &str = "/anemnez.extension.v1.Events/Watch";

/// One product's `Events/Call`, on `channel`, bounded on `clock`.
#[derive(Clone)]
pub struct EventsCall {
    channel: tonic::transport::Channel,
    clock: Clock,
}

impl EventsCall {
    #[must_use]
    pub fn new(channel: tonic::transport::Channel, clock: Clock) -> EventsCall {
        EventsCall { channel, clock }
    }
}

impl hydramq_events::wire::AsyncCall for EventsCall {
    async fn call(&self, request: &[u8], bound: Duration) -> Result<Vec<u8>, EventsError> {
        let sent = CallRequest { request: request.to_vec() }.encode_to_vec();
        let call = crate::unary(self.channel.clone(), CALL_PATH, sent, tonic::metadata::MetadataMap::new());
        let answered = self
            .clock
            .timeout(bound, call)
            .await
            .map_err(|_| EventsError::Unclear(format!("Events/Call did not answer within {bound:?}")))?;
        let bytes = answered.map_err(|status| refused_or_unclear("Events/Call", EVENTS_CALL_UNSERVED, &status))?;
        let reply = CallReply::decode(bytes.as_slice())
            .map_err(|e| EventsError::Malformed(format!("Events/Call's reply is not a CallReply: {e}")))?;
        Ok(reply.reply)
    }
}

/// One product's `Events/Watch`, held open: the frames the producer pushes, each pull bounded on `clock`
/// (CONTRACT.md `#a-products-events-are-pushed-through-one-watch`). A consumer reads with
/// `hydramq_events::wire::Watcher::new(EventsFrames::open(channel, clock, &request).await?, from, beat)`.
pub struct EventsFrames {
    stream: tonic::Streaming<Vec<u8>>,
    clock: Clock,
}

impl EventsFrames {
    /// Open the watch `request` (a `hydramq_events::wire::watch_request`) on `channel`, within `bound`.
    ///
    /// # Errors
    /// The product refused it, or did not answer within `bound`: [`EventsError::Unclear`].
    pub async fn open(
        channel: tonic::transport::Channel,
        clock: Clock,
        request: &[u8],
        bound: Duration,
    ) -> Result<EventsFrames, EventsError> {
        let sent = WatchRequest { request: request.to_vec() }.encode_to_vec();
        let path = http::uri::PathAndQuery::from_static(WATCH_PATH);
        let open = async {
            let mut grpc = tonic::client::Grpc::new(channel);
            grpc.ready().await.map_err(|e| tonic::Status::unavailable(e.to_string()))?;
            grpc.server_streaming(tonic::Request::new(sent), path, crate::Raw).await
        };
        let opened = clock
            .timeout(bound, open)
            .await
            .map_err(|_| EventsError::Unclear(format!("Events/Watch did not open within {bound:?}")))?;
        let stream = opened.map_err(|status| refused_or_unclear("Events/Watch", WATCH_UNSERVED, &status))?.into_inner();
        Ok(EventsFrames { stream, clock })
    }
}

impl hydramq_events::wire::AsyncFrames for EventsFrames {
    async fn pull(&mut self, bound: Duration) -> Result<Pulled, EventsError> {
        match self.clock.timeout(bound, self.stream.message()).await {
            Err(_) => Ok(Pulled::Silent),
            Ok(Ok(None)) => Ok(Pulled::Ended),
            Ok(Ok(Some(bytes))) => {
                let frame = WatchFrame::decode(bytes.as_slice())
                    .map_err(|e| EventsError::Malformed(format!("Events/Watch's frame is not a WatchFrame: {e}")))?;
                Ok(Pulled::Frame(frame.frame))
            }
            // The product ended the watch at its token's life, typed by its trailer (never its message): the Watcher
            // answers Read::Renew, and the consumer re-opens from where it reached (A m/25222).
            Ok(Err(status)) if renews(&status) => Ok(Pulled::Renew),
            Ok(Err(status)) => Err(busy(&status).unwrap_or_else(|| {
                EventsError::Unclear(format!("Events/Watch: {}: {}", status.code(), status.message()))
            })),
        }
    }
}

/// Whether `status` ended a watch for renewal: the product's typed trailer ([`END_METADATA_KEY`] =
/// [`WATCH_RENEW`]), read by value and never off the message, so a reworded message or a call's own `expired` never
/// reads as one (A m/25170, D m/25187). The consumer re-mints its token, re-opens, and resumes from its cursor.
#[must_use]
pub fn renews(status: &tonic::Status) -> bool {
    status.metadata().get(END_METADATA_KEY).and_then(|v| v.to_str().ok()) == Some(WATCH_RENEW)
}

/// A product's "the same call, later": its status's teaching is `Failed(Later { after_ms })`, the SDK's one typed
/// busy form (the face's `unread`, a product's own shed). That is [`EventsError::Busy`] with its wait, read by value
/// from the status's details and never off its code or words, so the follower's kernel owns the backoff (D m/49764,
/// rule 1). Every other status, an unreadable teaching included, is not busy, and its caller keeps it Unclear (rule 5).
fn busy(status: &tonic::Status) -> Option<EventsError> {
    let InDetails::Taught(teaching) = teaching_in(status.details()) else { return None };
    match teaching.outcome {
        Outcome::Failed(Recovery::Later { after_ms }) => {
            Some(EventsError::Busy { retry_after: Some(Duration::from_millis(after_ms)) })
        }
        _ => None,
    }
}

/// A product that does not serve the face's method (an older producer, or a Journal) answers
/// `Unimplemented`: a known answer, so it is refused by `name`, typed, never Unclear; anything else is.
fn refused_or_unclear(method: &str, name: &str, status: &tonic::Status) -> EventsError {
    if let Some(busy) = busy(status) {
        return busy;
    }
    if status.code() == tonic::Code::Unimplemented {
        return EventsError::Refused(hydramq_events::Refused::ByProducer {
            why: format!("{name}: {method} is not served here: {}", status.message()),
        });
    }
    EventsError::Unclear(format!("{method}: {}: {}", status.code(), status.message()))
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;
