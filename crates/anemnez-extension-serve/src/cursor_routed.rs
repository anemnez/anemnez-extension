//! The cursor face's items read from each event's own route (CONTRACT.md §2a; agora DELIVERY.md §1a "whose items"):
//! a producer whose events already name whom they are for, in the envelope's [`Route`], takes [`RoutedItems`] as its
//! [`CursorItems`] and maps nothing of its own (rule 2: one mapping of a route to an item, never one per producer).
//!
//! - **Whose.** An event is a recipient's item when its route names the recipient in `to` or `cc`. A route that names
//!   no one (empty `to` and `cc`, "whoever subscribes") is no one's item: it is never read as everyone's
//!   (`tell-broadcasts`), so a fact a producer left unrouted reaches no recipient by this face.
//! - **How soon.** The route's urgency (`later`, `soon`, `now`), and its empty urgency as UNSPECIFIED, which every
//!   client reads as LATER. An urgency the route can't hold is unreadable, by name, never guessed down to LATER.
//! - **What it tells.** Nothing: a route names whom and how soon, never words, and the body is content, so `told` is
//!   empty, the producer saying nothing.
//! - **Its key.** `<producer>/<subject>@<seq>`: stable across reads and hosts' replicas, so a client that is handed it
//!   twice can tell (DELIVERY §1b, a duplicate is recognisable).
//!
//! Pure (no I/O, no clock), as the face asks of its items.

use hydramq_events::{Event, URGENCIES};

use crate::cursor_host::CursorItems;
use crate::pb;

/// A route's urgency this face can't hold: the event is unreadable as an item, by name.
pub const ROUTE_URGENCY_UNKNOWN: &str = "route-urgency-unknown";

/// Items read from each event's own route: see the module.
#[derive(Debug, Clone, Copy, Default)]
pub struct RoutedItems;

impl CursorItems for RoutedItems {
    fn item(&self, event: &Event, recipient: &str) -> Result<Option<pb::CursorItem>, String> {
        let route = &event.route;
        if !route.to.iter().chain(&route.cc).any(|named| named == recipient) {
            return Ok(None);
        }
        Ok(Some(pb::CursorItem {
            position: 0,
            source_key: key_of(event),
            kind: event.kind.clone(),
            urgency: urgency_of(&route.urgency)? as i32,
            subject: event.subject.clone(),
            re: 0,
            sender: event.producer.clone(),
            // A route carries no words of the producer's for its recipient, and the body is content, never told
            // (CursorItem.told): a routed event tells nothing, so a client shows its kind and subject.
            told: String::new(),
        }))
    }
}

/// `event`'s stable key: `<producer>/<subject>@<seq>`.
#[must_use]
pub fn key_of(event: &Event) -> String {
    format!("{}/{}@{}", event.producer, event.subject, event.seq)
}

/// A route's urgency as the face's: empty is UNSPECIFIED (read as LATER by every client), and one the route's own list
/// doesn't hold is refused by name.
fn urgency_of(urgency: &str) -> Result<pb::CursorUrgency, String> {
    match urgency {
        "" => Ok(pb::CursorUrgency::Unspecified),
        "later" => Ok(pb::CursorUrgency::Later),
        "soon" => Ok(pb::CursorUrgency::Soon),
        "now" => Ok(pb::CursorUrgency::Now),
        other => Err(format!("{ROUTE_URGENCY_UNKNOWN}: the route's urgency {other:?} is none of {URGENCIES:?}")),
    }
}

#[cfg(test)]
#[path = "cursor_routed_tests.rs"]
mod tests;
