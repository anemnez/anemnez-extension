//! `told_capped`: what a producer tells a recipient is one line, capped (I m/95952; H m/95957; ergon:H/cursor-told).

use super::{TOLD_MAX, told_capped};

/// A short line is told as it is, trimmed; an empty one stays empty, never a line made up for it.
#[test]
fn a_short_line_is_told_as_it_is() {
    assert_eq!(told_capped("  answered: allowed "), "answered: allowed");
    assert_eq!(told_capped(""), "");
}

/// A line break or tab is a space, so `told` is always one line. Red while control characters pass through.
#[test]
fn a_told_line_is_one_line() {
    assert_eq!(told_capped("answered:\nallowed\tnow"), "answered: allowed now");
}

/// Past the cap it is cut at a char boundary with "…", never past TOLD_MAX bytes, even when the cut falls inside a
/// multi-byte char. Red while the cut ignores the boundary (a panic) or the ellipsis's own bytes.
#[test]
fn a_long_line_is_cut_at_a_char_boundary_within_the_cap() {
    for long in ["a".repeat(500), "é".repeat(300), format!("{}{}", "a".repeat(236), "日本語".repeat(10))] {
        let told = told_capped(&long);
        assert!(told.len() <= TOLD_MAX, "{} bytes", told.len());
        assert!(told.ends_with('…'), "{told}");
        assert!(told.len() > TOLD_MAX - 4 - 3, "kept as much as fits: {} bytes", told.len());
    }
    let exactly = "a".repeat(TOLD_MAX);
    assert_eq!(told_capped(&exactly), exactly, "at the cap it is kept whole");
}
