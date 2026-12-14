//! A call with no token, judged by its door (ergon:M/keys-by-door; D m/94067, O m/94064): what such a call shows of
//! itself ([`Door`]), and the keys that admit it by that ([`ByDoor`]).
//!
//! Agora, stoad and the house's CLIs read a product's Events face with no token yet. Once the rollout rule says every
//! instance has its key record, [`Keys::admit_absent`] refuses them. [`ByDoor`] holds D's four, once, so no product
//! answers `admit_absent` itself (trust/keys-from-principals):
//!
//! - **reads-only**: it admits a call with no token only to the Events face's reads ([`Door::reads`]). Anything that
//!   writes still needs a token, or whatever its own door proves.
//! - **this-host-only**: only a caller this host's accept judged ([`Door::local`]). A far caller is who the carrying
//!   Aegis read it to be, never who its call says it is: with a proven house signature it isn't absent at all (the log
//!   face reads it as a house principal, [`crate::log_events::house_of`], and never asks the verifier), and with neither
//!   a token nor that signature it is refused, whatever the rollout rule says (O, D m/94067).
//! - **a-token-is-never-excused**: the verifier asks this only of a call that carries no token header at all. One
//!   that is present, bad or unreadable, is checked whole and refused, never sent to the door; and one that verifies
//!   is admitted from any host, since the door's rule is never asked ahead of the token.
//! - **counted**: every call admitted with no token is counted by method and caller
//!   ([`Verifier::absent_by_caller`](crate::principal::Verifier::absent_by_caller)), so Health can say who still
//!   calls bare.
//!
//! A product takes it through `anemnez_service::principal_keys::keys_by_door`, beside `keys`, never by naming it.
//! When those callers carry tokens, it is the one place to turn off.

use std::sync::Arc;

use anemnez_extension::peer::Role;
use anemnez_extension::principal::{KeyRecord, Refusal};

use crate::accepted::Judged;
use crate::journal::{CALL_METHOD, EVENTS_METHOD, WATCH_METHOD};
use crate::log_events::local_or_far_house;
use crate::principal::Keys;

/// What a call carrying no token shows of itself, as the verifier asks [`Keys::admit_absent_at`]: its method, whether
/// that is a read of the Events face, and the peer its accept judged. Only the verifier makes one.
#[derive(Clone, Copy, Debug)]
pub struct Door<'a> {
    method: &'a str,
    reads: bool,
    judged: Option<&'a Judged>,
}

impl<'a> Door<'a> {
    /// The door of a call to `method` with no token, `request` its request.
    pub(crate) fn of<M>(method: &'a str, request: &'a tonic::Request<M>) -> Door<'a> {
        Door { method, reads: face_reads(method, request), judged: crate::accepted::judged(request) }
    }

    /// The method called.
    #[must_use]
    pub fn method(&self) -> &str {
        self.method
    }

    /// Whether the call reads the Events face and writes nothing: `Events/Events` and `Events/Watch`, and an
    /// `Events/Call` whose request is a read, a latest or an extent, as the plane's carried rule reads its kind. Any
    /// other method, a product's own included, and a Call whose kind can't be read, is a write here. Fail closed.
    #[must_use]
    pub fn reads(&self) -> bool {
        self.reads
    }

    /// Whether the caller is on this host: a peer this host's accept judged, as anything but a call Aegis carried from
    /// another host. A call that came in on no judged connection is not, nor one of a role the log face hasn't decided.
    /// Judged by the log face's one rule for a caller with no house principal ([`local_or_far_house`]), never a copy.
    #[must_use]
    pub fn local(&self) -> bool {
        local_or_far_house(self.judged.map(|j| j.role), false).is_ok()
    }

    /// Whether the call was carried from another host by Aegis ([`Role::Carried`]).
    #[must_use]
    pub fn far(&self) -> bool {
        self.judged.is_some_and(|j| j.role == Role::Carried)
    }

    /// Who is calling, as Health says it: this host's peer by its code identifier (`unsigned` when its code couldn't be
    /// read), a carried caller as `<identifier> via <node>` from aegisd's preface (`carried` with no preface), and
    /// `unjudged` for a call on no judged connection.
    #[must_use]
    pub fn caller(&self) -> String {
        match self.judged {
            None => "unjudged".to_owned(),
            Some(j) if j.role == Role::Carried => match &j.carried {
                Some(preface) => {
                    let who = preface.code.as_ref().map_or("unsigned", |code| code.identifier.as_str());
                    format!("{who} via {}", preface.node)
                }
                None => "carried".to_owned(),
            },
            Some(j) => j.peer.code.as_ref().map_or_else(|_| "unsigned".to_owned(), |code| code.identifier.clone()),
        }
    }
}

/// Whether a call to `method` reads the Events face alone, judged from `request`'s own bytes for a Call: the digest
/// layer's message, read by the plane's one reader. Pure.
fn face_reads<M>(method: &str, request: &tonic::Request<M>) -> bool {
    match method {
        EVENTS_METHOD | WATCH_METHOD => true,
        CALL_METHOD => crate::plane::call_reads(
            request
                .extensions()
                .get::<crate::digest::RequestMessage>()
                .and_then(|message| crate::plane::message_kind(&message.0)),
        ),
        _ => false,
    }
}

/// `keys`, with a call carrying no token admitted when it reads the Events face from this host's own door
/// ([`Door::local`], [`Door::reads`]), and refused when it isn't from this host, whatever `keys`' rollout rule says; a
/// local call that writes is `keys`' rollout rule's, as before. A token that is present is checked against `keys`,
/// always. A product takes it through `anemnez_service::principal_keys::keys_by_door`.
pub struct ByDoor(Arc<dyn Keys>);

impl ByDoor {
    /// `keys`, judged by the door for a local read with no token.
    #[must_use]
    pub fn new(keys: Arc<dyn Keys>) -> ByDoor {
        ByDoor(keys)
    }
}

#[tonic::async_trait]
impl Keys for ByDoor {
    async fn record(&self, issuer: &str) -> Result<KeyRecord, Refusal> {
        self.0.record(issuer).await
    }

    /// Asked with no door, it is the rollout rule's alone: a door is never assumed.
    async fn admit_absent(&self) -> bool {
        self.0.admit_absent().await
    }

    async fn admit_absent_at(&self, door: &Door<'_>) -> bool {
        if !door.local() {
            return false;
        }
        door.reads() || self.0.admit_absent_at(door).await
    }
}
