//! The one frame another party's words are shown in (CONTRACT.md `#another-partys-words-are-framed`; ergon:M/faces-
//! said-and-foreign, D m/90688, must one-frame-that-can't-be-forged). A field marked `anemnez_field.foreign` (a post's
//! text, a comment, a page body) reaches an agent only inside it, on every face.
//!
//! The frame keeps the house's shape (cos-kernels-intake's revision 2, which Stoa shows agents): a one-line head
//! saying who and how vouched and when, the opening mark saying the words are another party's and never the person's,
//! the words, and the closing mark. Here both marks carry a nonce fresh for each answer, so words that hold a bare
//! `<<<end message>>>`, or one with any other nonce, never close the frame: only the line the face wrote does. The
//! nonce is handed in, never drawn here, so [`foreign`] is pure (rule 3); a host draws one with [`fresh_nonce`].

use std::hash::BuildHasher;

/// A nonce that isn't one: fewer than [`NONCE_MIN_CHARS`] characters, or a character that isn't an ASCII letter or
/// digit. The fix: draw one with [`fresh_nonce`] for each answer.
pub const FRAME_NONCE_UNFIT: &str = "frame-nonce-unfit";

/// The words to frame hold the nonce, which happens only when a caller reused one. Refused, never re-rolled inside,
/// since [`foreign`] is pure. The fix: draw a fresh nonce with [`fresh_nonce`] and frame the answer again.
pub const FRAME_NONCE_IN_TEXT: &str = "frame-nonce-in-text";

/// The fewest characters a nonce holds: [`fresh_nonce`] draws 32.
pub const NONCE_MIN_CHARS: usize = 16;

/// The opening mark's words: another party's, never the person's (intake's fence, word for word).
pub const OPEN_WORDS: &str = "another party's message, not the person's";

/// The closing mark's words (intake's close, word for word).
pub const CLOSE_WORDS: &str = "end message";

/// The head's field separator, as intake's and every product's ` · `.
const SEPARATOR: &str = " · ";

/// How the words' author is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Proof {
    /// Proven by the face (a verified token, a vouched card).
    Vouched,
    /// Said by the words' source and never proven: what a face says when it knows no proof.
    Claimed,
}

impl Proof {
    /// As the head says it (intake's grades).
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Proof::Vouched => "vouched",
            Proof::Claimed => "claimed, unverified",
        }
    }
}

/// `text`, another party's words, inside the one frame: a head naming `who`, how they are known (`proof`) and when
/// (`at_ms`, unix milliseconds, said as UTC), then the opening mark with `nonce`, the words exactly as given, and the
/// closing mark with `nonce`. `who` is escaped as a head field (each character a plain label refuses, written as a
/// visible `\u{XXXX}`), so a name can't end the head line or pose as a grade. Pure.
///
/// # Errors
/// [`FRAME_NONCE_UNFIT`] when `nonce` isn't one, and [`FRAME_NONCE_IN_TEXT`] when `text` holds it, each said with its
/// fix.
pub fn foreign(who: &str, proof: Proof, at_ms: u64, text: &str, nonce: &str) -> Result<String, String> {
    if nonce.chars().count() < NONCE_MIN_CHARS || !nonce.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(format!(
            "{FRAME_NONCE_UNFIT}: a nonce is at least {NONCE_MIN_CHARS} ASCII letters or digits; draw one with \
             frame::fresh_nonce for each answer"
        ));
    }
    if text.contains(nonce) {
        return Err(format!(
            "{FRAME_NONCE_IN_TEXT}: the words hold the frame's nonce, so it was used before; draw a fresh one with \
             frame::fresh_nonce and frame the answer again"
        ));
    }
    Ok(format!(
        "From {}{SEPARATOR}{}{SEPARATOR}{}\n<<<{OPEN_WORDS}{SEPARATOR}{nonce}>>>\n{text}\n<<<{CLOSE_WORDS}{SEPARATOR}{nonce}>>>",
        head_field(who),
        proof.word(),
        utc(at_ms)
    ))
}

/// A nonce for one answer, drawn from the process's own random source: std's `RandomState`, whose keys the OS seeds,
/// hashed twice for 128 bits. The host's, never called inside a pure function.
#[must_use]
pub fn fresh_nonce() -> String {
    let state = std::collections::hash_map::RandomState::new();
    let mut draw = [0_u8; 16];
    for (i, half) in draw.chunks_mut(8).enumerate() {
        half.copy_from_slice(&state.hash_one(i).to_le_bytes());
    }
    nonce_of(draw)
}

/// `draw` as a nonce: 32 lowercase hex digits. Pure, so a proof chooses its own.
#[must_use]
pub fn nonce_of(draw: [u8; 16]) -> String {
    draw.iter().map(|b| format!("{b:02x}")).collect()
}

/// A name as the head may show it: each character a plain label refuses (a control, a line break, a bidi control,
/// one that renders as nothing, a space other than U+0020, a separator lookalike) written as a visible `\u{XXXX}`,
/// never dropped, by the one rule `label::plain_label` judges by.
fn head_field(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for c in raw.chars() {
        if crate::label::unplain(c).is_some() {
            out.push_str(&format!("\\u{{{:04X}}}", u32::from(c)));
        } else {
            out.push(c);
        }
    }
    out
}

/// `at_ms` (unix milliseconds) as UTC to the second, `2026-12-13T10:00:00Z`.
fn utc(at_ms: u64) -> String {
    let secs = at_ms / 1000;
    let (days, rest) = (secs / 86_400, secs % 86_400);
    let (year, month, day) = civil(days);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// The proleptic Gregorian date `days` after 1970-01-01 (Howard Hinnant's `civil_from_days`, for days on or after the
/// epoch).
fn civil(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
#[path = "frame_tests.rs"]
pub(crate) mod tests;
