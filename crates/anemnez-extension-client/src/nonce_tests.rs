//! The face's nonce (E m/92917, the-nonce-is-the-os-own): drawn from the OS, never from a hasher's keys.

use anemnez_extension::frame::{Proof, foreign};

/// A drawn nonce is 32 hex digits, a different one each draw, and one a frame takes.
#[test]
fn a_fresh_nonce_is_fit_and_new_each_time() {
    let (a, b) = (crate::fresh_nonce().expect("drawn"), crate::fresh_nonce().expect("drawn"));
    assert_ne!(a, b, "fresh each answer");
    for nonce in [&a, &b] {
        assert_eq!(nonce.len(), 32, "{nonce}");
        assert!(nonce.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()), "{nonce}");
        assert!(foreign("G", Proof::Claimed, 0, "hi", nonce).is_ok());
    }
}
