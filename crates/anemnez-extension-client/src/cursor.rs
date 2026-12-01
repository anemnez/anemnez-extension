//! A product's cursor face, asked (CONTRACT.md §2a; ergon:H/cursor-face, step d): `Cursor/Next` and `Cursor/Commit`,
//! the two calls a delivery client (hydramq-deliver, DELIVERY.md §1b) makes of a producer, through the one transport
//! every reader takes ([`crate::Carries`], a local socket or a carried target through Aegis). Bounded on the injected
//! clock, each answers the face's reply by value, or why it couldn't, by name: never a guessed mark.

use std::time::Duration;

use anemnez_clock::Clock;
use anemnez_extension::cursor::wire::{CursorCommitRequest, CursorMarks, CursorNextReply, CursorNextRequest};
use anemnez_extension::cursor::{COMMIT_PATH, NEXT_PATH};
use prost::Message;

/// Why a cursor call answered no reply, by name. Never a mark: a client that reads this keeps its own position and
/// asks again, or acts on the refusal's name.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CursorUnread {
    /// No answer within the bound, the product unreachable, or the face's own "unclear" (a commit that may have
    /// landed, marks it couldn't read in time, a range read cut short): asking again is safe, since a mark only rises.
    Unanswered(String),
    /// The face, or the plane in front of it, refused: its house-form words, the refusal's name first
    /// (`cursor-not-yours`, `commit-past-end`, `cursor-item-unreadable` naming its position, `cursor-face-unserved`, …).
    /// Asking again the same way is refused again.
    Refused(String),
    /// An answer that isn't the call's reply.
    Malformed(String),
}

impl CursorUnread {
    /// The reason's name.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            CursorUnread::Unanswered(_) => "cursor-unanswered",
            CursorUnread::Refused(_) => "cursor-refused",
            CursorUnread::Malformed(_) => "cursor-malformed",
        }
    }
}

impl std::fmt::Display for CursorUnread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CursorUnread::Unanswered(why) | CursorUnread::Refused(why) | CursorUnread::Malformed(why) => {
                write!(f, "{}: {why}", self.name())
            }
        }
    }
}

impl std::error::Error for CursorUnread {}

/// `recipient`'s items past `after`, at most `max`, with its marks: `Cursor/Next` on `channel`, within `within`.
///
/// # Errors
/// [`CursorUnread`], by name.
pub async fn next(
    channel: impl crate::Carries,
    clock: &Clock,
    within: Duration,
    asked: &CursorNextRequest,
) -> Result<CursorNextReply, CursorUnread> {
    let bytes = call(channel, clock, within, NEXT_PATH, asked.encode_to_vec()).await?;
    CursorNextReply::decode(bytes.as_slice())
        .map_err(|e| CursorUnread::Malformed(format!("Cursor/Next's answer isn't a CursorNextReply: {e}")))
}

/// One mark moved: `Cursor/Commit` on `channel`, within `within`. The answer is the marks as they now stand.
///
/// # Errors
/// [`CursorUnread`], by name. A commit [`CursorUnread::Unanswered`] may have landed: the next `next`'s marks say.
pub async fn commit(
    channel: impl crate::Carries,
    clock: &Clock,
    within: Duration,
    asked: &CursorCommitRequest,
) -> Result<CursorMarks, CursorUnread> {
    let bytes = call(channel, clock, within, COMMIT_PATH, asked.encode_to_vec()).await?;
    let reply = anemnez_extension::cursor::wire::CursorCommitReply::decode(bytes.as_slice())
        .map_err(|e| CursorUnread::Malformed(format!("Cursor/Commit's answer isn't a CursorCommitReply: {e}")))?;
    reply.marks.ok_or_else(|| CursorUnread::Malformed("Cursor/Commit answered no marks".into()))
}

/// One unary call, bounded, its status read by its kind: Unavailable (the face's "unclear", or no transport) is
/// asking-again-is-safe, anything else a refusal by name.
async fn call(
    channel: impl crate::Carries,
    clock: &Clock,
    within: Duration,
    path: &'static str,
    request: Vec<u8>,
) -> Result<Vec<u8>, CursorUnread> {
    let call = crate::unary(channel, path, request, tonic::metadata::MetadataMap::new());
    let answered = clock
        .timeout(within, call)
        .await
        .map_err(|_| CursorUnread::Unanswered(format!("{path} didn't answer within {within:?}")))?;
    answered.map_err(|status| match status.code() {
        tonic::Code::Unavailable | tonic::Code::DeadlineExceeded | tonic::Code::Cancelled => {
            CursorUnread::Unanswered(status.message().to_owned())
        }
        _ => CursorUnread::Refused(status.message().to_owned()),
    })
}

#[cfg(test)]
#[path = "cursor_tests.rs"]
mod tests;
