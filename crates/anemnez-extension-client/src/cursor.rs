//! A product's cursor face, asked (CONTRACT.md §2a; ergon:H/cursor-face, step d): `Cursor/Next` and `Cursor/Commit`,
//! the two calls a delivery client (hydramq-deliver, DELIVERY.md §1b) makes of a producer, through the one transport
//! every reader takes ([`crate::Carries`], a local socket or a carried target through Aegis). Bounded on the injected
//! clock, each answers the face's reply by value, or why it couldn't, by name: never a guessed mark.

use std::time::Duration;

use anemnez_clock::Clock;
use anemnez_extension::cursor::wire::{CursorCommitRequest, CursorMarks, CursorNextReply, CursorNextRequest};
use anemnez_extension::cursor::{COMMIT_PATH, NEXT_PATH};
use prost::Message;

/// The least `within` a [`next`] may be asked with: the face's own Next bound (-serve's `NEXT_WITHIN`, 1.2 s) and a
/// margin for the answer's way back (D m/62090, M m/62091). A caller's bound inside the face's would cut every slow but
/// sound answer as Unanswered, the inner and outer inverted from outside. Held above -serve's bound by a row.
pub const NEXT_WITHIN_AT_LEAST: Duration = Duration::from_millis(1_300);

/// The least `within` a [`commit`] may be asked with: the face's commit waits (its marks read, its range read and its
/// port's commit, 1.4 s together) and the same margin, which is DELIVERY §1b's `SOURCE_WITHIN`, 1.5 s. Held by a row.
pub const COMMIT_WITHIN_AT_LEAST: Duration = Duration::from_millis(1_500);

/// A `within` shorter than its call's floor, said by name with nothing asked.
pub const CURSOR_WITHIN_TOO_SHORT: &str = "cursor-within-too-short";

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
    /// The caller's own ask couldn't be sent as asked (a `within` under the call's floor): nothing was asked.
    Misasked(String),
}

impl CursorUnread {
    /// The reason's name.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            CursorUnread::Unanswered(_) => "cursor-unanswered",
            CursorUnread::Refused(_) => "cursor-refused",
            CursorUnread::Malformed(_) => "cursor-malformed",
            CursorUnread::Misasked(_) => "cursor-misasked",
        }
    }
}

impl std::fmt::Display for CursorUnread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CursorUnread::Unanswered(why)
            | CursorUnread::Refused(why)
            | CursorUnread::Malformed(why)
            | CursorUnread::Misasked(why) => {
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
    at_least(within, NEXT_WITHIN_AT_LEAST)?;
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
    at_least(within, COMMIT_WITHIN_AT_LEAST)?;
    let bytes = call(channel, clock, within, COMMIT_PATH, asked.encode_to_vec()).await?;
    let reply = anemnez_extension::cursor::wire::CursorCommitReply::decode(bytes.as_slice())
        .map_err(|e| CursorUnread::Malformed(format!("Cursor/Commit's answer isn't a CursorCommitReply: {e}")))?;
    reply.marks.ok_or_else(|| CursorUnread::Malformed("Cursor/Commit answered no marks".into()))
}

/// A `within` under `floor` refused by name, with nothing asked.
fn at_least(within: Duration, floor: Duration) -> Result<(), CursorUnread> {
    if within < floor {
        return Err(CursorUnread::Misasked(format!(
            "{CURSOR_WITHIN_TOO_SHORT}: within {within:?} is under the face's own bound and margin, {floor:?}; a \
             shorter one would cut sound answers as unanswered, so ask with at least {floor:?}"
        )));
    }
    Ok(())
}

/// Whether `message` opens with a house refusal name, `<kebab-name>:` (the face's and the plane's house form).
fn names_a_refusal(message: &str) -> bool {
    message.split_once(':').is_some_and(|(name, _)| {
        !name.is_empty()
            && name.contains('-')
            && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    })
}

/// One unary call, bounded, its status read by its kind (rule 5). Unavailable, DeadlineExceeded and Cancelled (the
/// face's "unclear", or no transport) and Unknown (what tonic says when the transport broke mid-call: a stream reset,
/// a GOAWAY, a body cut short) are asking-again-is-safe. Internal is a refusal only when its words open with a house
/// refusal name, else the transport's. Anything else is a refusal by name (M m/62091).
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
        tonic::Code::Unavailable | tonic::Code::DeadlineExceeded | tonic::Code::Cancelled | tonic::Code::Unknown => {
            CursorUnread::Unanswered(status.message().to_owned())
        }
        tonic::Code::Internal if !names_a_refusal(status.message()) => {
            CursorUnread::Unanswered(status.message().to_owned())
        }
        _ => CursorUnread::Refused(status.message().to_owned()),
    })
}

#[cfg(test)]
#[path = "cursor_tests.rs"]
mod tests;
