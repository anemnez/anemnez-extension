//! The per-entry rows, moved with `check()` from anemnez-service's manifest rows (H m/66431): a port not named reads
//! 443, a key an entry doesn't know is refused, the why's cap counts characters, and every malformed shape is refused
//! as `egress-malformed`.

use super::*;

#[test]
fn a_port_not_named_reads_443_and_an_unknown_key_is_refused() {
    let entry: Egress = serde_json::from_str(r#"{"host":"api.github.com","why":"w"}"#).expect("no port reads");
    assert_eq!(entry.port, EGRESS_PORT);
    assert_eq!(entry.check(), Ok(()));
    assert!(
        serde_json::from_str::<Egress>(r#"{"host":"a.b","why":"w","suffix":".b"}"#).is_err(),
        "deny_unknown_fields"
    );
    assert_eq!(Egress::new("hooks.slack.com", "Slack").on_port(8443).port, 8443);
}

#[test]
fn the_whys_cap_counts_characters_not_bytes() {
    assert_eq!(Egress::new("api.github.com", &"é".repeat(EGRESS_WHY_MAX)).check(), Ok(()));
    let over = Egress::new("api.github.com", &"w".repeat(EGRESS_WHY_MAX + 1)).check();
    assert!(over.is_err_and(|e| e.starts_with("egress-malformed: ")));
}

#[test]
fn every_malformed_entry_is_refused_by_name() {
    for (host, port, why) in [
        ("API.github.com", 443, "w"),
        ("https://api.github.com", 443, "w"),
        ("api.github.com/x", 443, "w"),
        ("api.github.com:443", 443, "w"),
        ("*.github.com", 443, "w"),
        ("10.0.0.1", 443, "w"),
        ("intranet", 443, "w"),
        ("-a.github.com", 443, "w"),
        ("a..com", 443, "w"),
        ("", 443, "w"),
        ("api.github.com", 0, "w"),
        ("api.github.com", 443, ""),
        ("api.github.com", 443, "  "),
        ("api.github.com", 443, "two\nlines"),
        ("api.github.com", 443, "carriage\rreturn"),
        ("api.github.com", 443, "\u{1b}[2Jcleared"),
        ("api.github.com", 443, "a\ttab"),
        ("api.github.com", 443, "del\u{7f}"),
        ("api.github.com", 443, "c1\u{9b}31m"),
    ] {
        let refused = Egress::new(host, why).on_port(port).check().expect_err("a malformed egress");
        assert!(refused.starts_with("egress-malformed: "), "{host:?} {port} {why:?}: {refused}");
    }
}
