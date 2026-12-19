//! Another of the plane's methods, judged as a direct call of it by the caller in hand (D m/104533 (b) one call, one
//! judgment; ergon:M/hh-2-sdk-verbs): what a handler whose call only carries another call asks before it makes it, as
//! the SDK's `JobStart` does for the long method it starts.
//!
//! - **The plane's own rules, once.** [`AsDirect::judge`] judges the request a direct call would have arrived as by the
//!   very rules the call in hand passed: who reaches the method, who is shown it, whether the product offers it. A
//!   carrier's own options never stand in for them.
//! - **Who calls is the connection's, never the message's.** What the accept judged, the caller the SDK's admission
//!   found and a bound this plane sealed go over, with the call's metadata. What was found for the carrying method
//!   alone does not: its claim, its permission, its resource, and the digest of its own message, so a method whose token
//!   binds its request reads none here and refuses.
//! - **What a handler reads is what it would have read.** The request answered carries the method's own
//!   [`HeldTo`](crate::HeldTo), [`Resource`](crate::Resource), claim and product caller, so the product's own gates,
//!   consent among them, judge it as they judge a direct call.
//! - **Its reply is held to its caps** ([`AsDirect::holds_reply`]), since it never passes the layer that counts one.

use std::sync::Arc;

use anemnez_extension::caller::Caller;
use bytes::Bytes;

use super::{ApiPlaneLayer, CarriedBound, PlaneRefusal, carry, refused};
use crate::accepted::Judged;

/// On a request [`AsDirect::judge`] answered: no digest is on it, since its message came inside another call's, so a
/// verifier can say that rather than fault the token (E m/104695).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ThroughAnother;

/// What judges another method of this plane for the caller in hand: on every call the plane admitted, read with
/// [`AsDirect::of`]. Cheap to clone.
#[derive(Clone, Debug)]
pub struct AsDirect(Arc<ApiPlaneLayer>);

impl AsDirect {
    pub(super) fn of_plane(rules: &Arc<ApiPlaneLayer>) -> AsDirect {
        AsDirect(Arc::clone(rules))
    }

    /// The one on `request`.
    ///
    /// # Errors
    /// The plane's not-judged refusal when there is none: no plane admitted this request, so nothing here can judge
    /// another for its caller.
    #[expect(clippy::result_large_err, reason = "tonic's own Status, as every handler returns it")]
    pub fn of<M>(request: &tonic::Request<M>) -> Result<AsDirect, tonic::Status> {
        request.extensions().get::<AsDirect>().cloned().ok_or_else(|| refused(PlaneRefusal::NotJudged.name(), ""))
    }

    /// `message`, the encoded request of the method at `path`, as the request a direct call of it by `carrier`'s caller
    /// would have reached its handler as. The contract's own `Events/Call` from a carried or a house caller is admitted by
    /// the kind in its message, read only where the call itself arrives, so asked about here it is refused.
    ///
    /// # Errors
    /// The refusal a direct call would have heard: the plane's, by its name; the resource's; and UNIMPLEMENTED, as the
    /// router answers it, for a `path` that is no gRPC path.
    #[expect(clippy::result_large_err, reason = "tonic's own Status, as every handler returns it")]
    pub fn judge<M>(
        &self,
        carrier: &tonic::Request<M>,
        path: &str,
        message: Bytes,
    ) -> Result<tonic::Request<Bytes>, tonic::Status> {
        let uri: http::Uri = path
            .parse()
            .ok()
            .filter(|uri: &http::Uri| uri.path() == path && uri.query().is_none() && path.matches('/').count() == 2)
            .ok_or_else(|| tonic::Status::unimplemented(""))?;
        let mut asked = http::Request::new(tonic::body::empty_body());
        *asked.method_mut() = http::Method::POST;
        *asked.uri_mut() = uri;
        *asked.headers_mut() = carrier.metadata().clone().into_headers();
        // The carrying call's own wait, never the method's.
        asked.headers_mut().remove("grpc-timeout");
        let found = carrier.extensions();
        let over = asked.extensions_mut();
        if let Some(judged) = found.get::<Judged>() {
            over.insert(judged.clone());
        }
        if let Some(caller) = found.get::<Caller>() {
            over.insert(caller.clone());
        }
        if let Some(bound) = found.get::<CarriedBound>() {
            over.insert(bound.clone());
        }
        let admitted = self.0.judge(&mut asked).map_err(|name| refused(name, path))?;
        carry(asked.extensions_mut(), admitted);
        if let Some(resource) = self.0.resources.of_call(path, &message).map_err(|refusal| *refusal)? {
            asked.extensions_mut().insert(resource);
        }
        asked.extensions_mut().insert(self.clone());
        asked.extensions_mut().insert(ThroughAnother);
        let (parts, _) = asked.into_parts();
        Ok(tonic::Request::from_parts(
            tonic::metadata::MetadataMap::from_headers(parts.headers),
            parts.extensions,
            message,
        ))
    }

    /// Whether `reply`, the encoded reply of the method at `path`, is within the caps its descriptor states.
    ///
    /// # Errors
    /// [`REPLY_PAST_AT_MOST`](crate::reply_cap::REPLY_PAST_AT_MOST), as a direct call's reply past one is answered.
    #[expect(clippy::result_large_err, reason = "tonic's own Status, as every handler returns it")]
    pub fn holds_reply(&self, path: &str, reply: &[u8]) -> Result<(), tonic::Status> {
        self.0.caps.holds(path, reply).map_err(|refusal| *refusal)
    }
}

#[cfg(test)]
#[path = "plane_direct_tests.rs"]
mod tests;
