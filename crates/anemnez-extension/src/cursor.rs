//! The cursor face's messages as they ride the wire (CONTRACT.md §2a), for a reader with no generated types: field for
//! field and number for number with `cursor.proto` (held by -serve's row against its generated types), as Health's are.
//! A delivery client (hydramq-deliver) asks through `anemnez-extension-client`'s `cursor` calls, which encode and
//! decode these.
//!
//! Every message is `#[non_exhaustive]` (M's should on h-cursor-wire): a caller builds one from `Default` and sets its
//! fields, so a field `cursor.proto` gains later is a patch here, never a break in every caller's literal.

/// The cursor face's method paths.
pub const NEXT_PATH: &str = "/anemnez.extension.v1.Cursor/Next";
/// `Cursor/Commit`'s path.
pub const COMMIT_PATH: &str = "/anemnez.extension.v1.Cursor/Commit";

/// The most bytes a [`wire::CursorItem`]'s `told` holds, its "…" included.
pub const TOLD_MAX: usize = 240;

/// `line` as an item's `told`: one line (each line break and tab a space), at most [`TOLD_MAX`] bytes, cut at a char
/// boundary with "…" when it was longer. A producer sets `told` through this, and a reader caps what it was handed
/// again, never trusting its length. Pure.
#[must_use]
pub fn told_capped(line: &str) -> String {
    let one: String = line.trim().chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if one.len() <= TOLD_MAX {
        return one;
    }
    let mut end = TOLD_MAX - '…'.len_utf8();
    while !one.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", one[..end].trim_end())
}

#[cfg(test)]
#[path = "cursor_told_tests.rs"]
mod told_tests;

/// `cursor.proto`'s messages.
pub mod wire {
    use prost::{Message, Oneof};

    /// `anemnez.extension.v1.CursorMarks`.
    #[derive(Clone, Copy, PartialEq, Eq, Message)]
    #[non_exhaustive]
    pub struct CursorMarks {
        #[prost(uint64, tag = "1")]
        pub acked: u64,
        #[prost(uint64, tag = "2")]
        pub handed: u64,
    }

    /// `anemnez.extension.v1.CursorItem`.
    #[derive(Clone, PartialEq, Eq, Message)]
    #[non_exhaustive]
    pub struct CursorItem {
        #[prost(uint64, tag = "1")]
        pub position: u64,
        #[prost(string, tag = "2")]
        pub source_key: String,
        #[prost(string, tag = "3")]
        pub kind: String,
        /// `CursorUrgency`: 0 unspecified (read as later), 1 later, 2 soon, 3 now.
        #[prost(int32, tag = "4")]
        pub urgency: i32,
        #[prost(string, tag = "5")]
        pub subject: String,
        #[prost(uint64, tag = "6")]
        pub re: u64,
        #[prost(string, tag = "7")]
        pub sender: String,
        /// What the recipient is told, in the producer's own words: one line, never the content and never a secret, at
        /// most [`super::TOLD_MAX`] bytes ([`super::told_capped`]). Empty: the producer said nothing.
        #[prost(string, tag = "8")]
        pub told: String,
    }

    /// `anemnez.extension.v1.CursorNextRequest`.
    #[derive(Clone, PartialEq, Eq, Message)]
    #[non_exhaustive]
    pub struct CursorNextRequest {
        #[prost(string, tag = "1")]
        pub recipient: String,
        #[prost(uint64, tag = "2")]
        pub after: u64,
        #[prost(uint32, tag = "3")]
        pub max: u32,
    }

    /// `anemnez.extension.v1.CursorNextReply`.
    #[derive(Clone, PartialEq, Eq, Message)]
    #[non_exhaustive]
    pub struct CursorNextReply {
        #[prost(message, optional, tag = "1")]
        pub marks: Option<CursorMarks>,
        #[prost(int64, tag = "2")]
        pub read_at_ms: i64,
        #[prost(oneof = "Answer", tags = "3, 4")]
        pub answer: Option<Answer>,
        /// The log's id: empty is unknown.
        #[prost(string, tag = "5")]
        pub log: String,
    }

    /// `CursorNextReply.answer`.
    #[derive(Clone, PartialEq, Eq, Oneof)]
    #[non_exhaustive]
    pub enum Answer {
        #[prost(message, tag = "3")]
        Items(CursorItems),
        #[prost(message, tag = "4")]
        Trimmed(CursorTrimmed),
    }

    /// `anemnez.extension.v1.CursorItems`.
    #[derive(Clone, PartialEq, Eq, Message)]
    #[non_exhaustive]
    pub struct CursorItems {
        #[prost(message, repeated, tag = "1")]
        pub items: Vec<CursorItem>,
        #[prost(uint64, tag = "2")]
        pub scanned_to: u64,
    }

    /// `anemnez.extension.v1.CursorTrimmed`.
    #[derive(Clone, Copy, PartialEq, Eq, Message)]
    #[non_exhaustive]
    pub struct CursorTrimmed {
        #[prost(uint64, tag = "1")]
        pub from: u64,
        #[prost(uint64, tag = "2")]
        pub to: u64,
    }

    /// `anemnez.extension.v1.CursorCommitRequest`.
    #[derive(Clone, PartialEq, Eq, Message)]
    #[non_exhaustive]
    pub struct CursorCommitRequest {
        #[prost(string, tag = "1")]
        pub recipient: String,
        /// `CursorMark`: 0 unspecified (refused), 1 acked, 2 handed.
        #[prost(int32, tag = "2")]
        pub mark: i32,
        #[prost(uint64, tag = "3")]
        pub through: u64,
        #[prost(string, tag = "4")]
        pub session: String,
        #[prost(message, optional, tag = "5")]
        pub skip: Option<CursorSkip>,
        /// The log the client's marks came from: empty is unchecked.
        #[prost(string, tag = "6")]
        pub log: String,
    }

    /// `anemnez.extension.v1.CursorSkip`.
    #[derive(Clone, PartialEq, Eq, Message)]
    #[non_exhaustive]
    pub struct CursorSkip {
        #[prost(uint64, tag = "1")]
        pub position: u64,
        #[prost(string, tag = "2")]
        pub why: String,
    }

    /// `anemnez.extension.v1.CursorCommitReply`.
    #[derive(Clone, Copy, PartialEq, Eq, Message)]
    #[non_exhaustive]
    pub struct CursorCommitReply {
        #[prost(message, optional, tag = "1")]
        pub marks: Option<CursorMarks>,
    }
}
