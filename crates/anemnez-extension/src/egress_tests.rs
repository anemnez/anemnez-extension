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

/// Contract 28's class (D m/83283, m/83287; H m/83290): spelt kebab-case, a key it doesn't know refused, and its why
/// held to an entry's one rule. SEEN RED with the class's check accepting any why.
#[test]
fn a_class_reads_kebab_case_and_its_why_is_an_entrys() {
    let granted: EgressClass =
        serde_json::from_str(r#"{"class":"person-granted","why":"remote MCP servers each granted by the person"}"#)
            .expect("reads");
    assert_eq!(granted, EgressClass::new(Class::PersonGranted, "remote MCP servers each granted by the person"));
    assert_eq!(granted.check(), Ok(()));
    let configured: EgressClass =
        serde_json::from_str(r#"{"class":"operator-configured","why":"its upstreams"}"#).expect("reads");
    assert_eq!(configured.class.to_string(), "operator-configured");
    assert!(serde_json::from_str::<EgressClass>(r#"{"class":"any","why":"w"}"#).is_err(), "no class but the two");
    assert!(serde_json::from_str::<EgressClass>(r#"{"class":"person-granted","why":"w","hosts":[]}"#).is_err());
    for why in ["", " ", "two\nlines", &"w".repeat(EGRESS_WHY_MAX + 1)] {
        let refused = EgressClass::new(Class::PersonGranted, why).check();
        assert!(
            refused.as_ref().is_err_and(|e| e.starts_with("egress-malformed: the person-granted class")),
            "{why:?}: {refused:?}"
        );
    }
}

/// D's bound (m/83328): an operator-configured class may carry a public suffix, a host it admits is the suffix or a
/// name under it, and one outside is refused by name without naming the host. A person-granted class takes none.
/// SEEN RED with admits matching a bare suffix (evilatlassian.net), and with admits not checking the host first.
#[test]
fn a_configured_class_admits_only_hosts_within_its_bound() {
    let jira = EgressClass::new(Class::OperatorConfigured, "each instance's own Jira site").within("atlassian.net");
    assert_eq!(jira.check(), Ok(()));
    for inside in ["atlassian.net", "acme.atlassian.net", "eu.acme.atlassian.net"] {
        assert_eq!(jira.admits(inside), Ok(()), "{inside}");
    }
    for outside in ["evilatlassian.net", "atlassian.net.evil.test", "acme.atlassian.com"] {
        let refused = jira.admits(outside).expect_err(outside);
        assert!(
            refused.starts_with(
                "egress-out-of-bound: a configured host is outside the operator-configured class's bound atlassian.net"
            ),
            "{refused}"
        );
        assert!(!refused.contains(outside), "the host is never said: {refused}");
    }
    let read: EgressClass =
        serde_json::from_str(r#"{"class":"operator-configured","why":"w","within":"atlassian.net"}"#).expect("reads");
    assert_eq!(read, EgressClass::new(Class::OperatorConfigured, "w").within("atlassian.net"));
    assert!(
        EgressClass::new(Class::OperatorConfigured, "w").within("*.atlassian.net").check().is_err(),
        "a name, never a pattern"
    );
    assert!(
        EgressClass::new(Class::PersonGranted, "w").within("atlassian.net").check().is_err(),
        "a grant is never bound"
    );
    assert_eq!(EgressClass::new(Class::OperatorConfigured, "w").admits("anything.test"), Ok(()), "unbounded");
    // J's should admits-checks-the-host: a host is a name before it is in bound.
    for malformed in
        [".atlassian.net", "a..atlassian.net", "https://acme.atlassian.net", "10.0.0.1", "ACME.atlassian.net"]
    {
        let refused = jira.admits(malformed).expect_err(malformed);
        assert!(
            refused.starts_with("egress-malformed: a configured host for the operator-configured class"),
            "{refused}"
        );
        assert!(!refused.contains(malformed), "the host is never said: {refused}");
    }
    assert!(EgressClass::new(Class::OperatorConfigured, "w").admits("10.0.0.1").is_err(), "unbounded, still a name");
}
