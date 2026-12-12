//! Hosts chosen at run time (contract 28; ergon:M/egress-person-granted): a person's grant or an operator's config sets
//! them through the one writer, and every clone of the one client admits them at its next request.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use anemnez_clock::ManualClock;
use http::{HeaderMap, Method, StatusCode};

use crate::tests::{
    NAME, V4, V6, answered, configured_world, granted, granted_world, ok, pki, redirect, roots, serve, serve_plain,
};
use crate::{
    BuildError, Class, Client, Dial, EGRESS_CLASS_UNDECLARED, Egress, EgressClass, Outcome, Refused, Request, RunTime,
};

/// The loopback host, as a loopback entry names it.
const LO: &str = crate::EGRESS_LOOPBACK_HOST;

fn get(url: &str) -> Request {
    Request {
        method: Method::GET,
        url: url.to_owned(),
        headers: HeaderMap::new(),
        body: bytes::Bytes::new(),
        bound: std::time::Duration::from_secs(5),
        max_body: 1 << 16,
        credentials: Vec::new(),
    }
}

/// A host is refused before it is granted, answered once the one writer sets it (through a clone made before the
/// grant), and refused again once a later set leaves it out: the list is what was last granted, never more. SEEN RED
/// with admission reading the manifest's list only.
#[tokio::test(flavor = "multi_thread")]
async fn a_granted_host_is_admitted_by_every_clone_and_a_revoked_one_is_refused() {
    let pki = pki(&[NAME]);
    let (w, hosts) = granted_world(&pki);
    let (dial, client) = (&w.dial, &w.client);
    let served = serve(&w.net, 443, &pki, |_| ok("granted"));
    let earlier = client.clone();
    let url = format!("https://{NAME}/");
    let before = earlier.send(get(&url)).await;
    assert!(matches!(&before, Outcome::Refused(Refused::NotListed { host, port: 443 }) if host == NAME), "{before:?}");
    hosts.set(vec![granted(NAME)]).expect("granted");
    let (status, body) = answered(earlier.send(get(&url)).await);
    assert_eq!((status, &body[..]), (StatusCode::OK, &b"granted"[..]));
    assert_eq!(client.run_time().len(), 1, "every clone reads the one list");
    hosts.set(Vec::new()).expect("revoked");
    let after = client.send(get(&url)).await;
    assert!(matches!(after, Outcome::Refused(Refused::NotListed { .. })), "{after:?}");
    assert_eq!(served.accepted.load(Ordering::SeqCst), 1, "only the granted request reached it");
    assert_eq!(dial.dialled(), vec![format!("{NAME}:443")]);
}

/// A set is all or none, and each refusal is said by name with its fix: a class the manifest doesn't declare, an entry
/// that isn't one, and a configured host outside its class's bound. The list stays as it was.
#[test]
fn a_set_with_any_refusal_changes_nothing_and_says_each() {
    let pki = pki(&[NAME]);
    let clock = ManualClock::new();
    let dial: Arc<dyn Dial> = Arc::new(crate::TcpDial);
    let classes = vec![
        EgressClass::new(Class::PersonGranted, "remote MCP servers"),
        EgressClass::new(Class::OperatorConfigured, "the site's API").within("atlassian.net"),
    ];
    let (client, hosts) =
        Client::with_dial_classes(Vec::new(), classes, roots(&pki), dial, clock.clock()).expect("a client");
    hosts.set(vec![granted("mcp.example.com")]).expect("granted");
    let refused = hosts
        .set(vec![
            granted("mcp.example.com"),
            granted("192.0.2.1"),
            RunTime::new(Class::OperatorConfigured, Egress::new("acme.atlassian.net", "the site")),
            RunTime::new(Class::OperatorConfigured, Egress::new("evil.example.com", "the site")),
        ])
        .expect_err("refused");
    assert_eq!(refused.len(), 2, "{refused:?}");
    assert!(refused[0].starts_with("egress-malformed"), "{}", refused[0]);
    assert!(refused[1].starts_with("egress-out-of-bound"), "{}", refused[1]);
    let undeclared = {
        let only_granted = vec![EgressClass::new(Class::PersonGranted, "remote MCP servers")];
        let dial: Arc<dyn Dial> = Arc::new(crate::TcpDial);
        let (_, hosts) =
            Client::with_dial_classes(Vec::new(), only_granted, roots(&pki), dial, clock.clock()).expect("a client");
        hosts.set(vec![RunTime::new(Class::OperatorConfigured, Egress::new("acme.atlassian.net", "x"))])
    };
    let undeclared = undeclared.expect_err("undeclared");
    assert!(undeclared[0].starts_with(EGRESS_CLASS_UNDECLARED) && undeclared[0].contains("[[egress_class]]"));
    let now: Vec<_> = client.run_time().iter().map(|r| r.entry.host.clone()).collect();
    assert_eq!(now, ["mcp.example.com"], "the refused set changed nothing");
}

/// A client with only a class builds, its run-time list empty until set; one with neither a list nor a class is
/// Empty, and a malformed class is refused at build.
#[test]
fn a_client_of_classes_alone_builds_and_one_of_nothing_is_empty() {
    let pki = pki(&[NAME]);
    let clock = ManualClock::new();
    let build = |classes: Vec<EgressClass>| {
        let dial: Arc<dyn Dial> = Arc::new(crate::TcpDial);
        Client::with_dial_classes(Vec::new(), classes, roots(&pki), dial, clock.clock()).map(|(c, _)| c)
    };
    let granted_only = build(vec![EgressClass::new(Class::PersonGranted, "remote MCP servers")]).expect("builds");
    assert!(granted_only.run_time().is_empty() && granted_only.list().is_empty());
    assert!(matches!(build(Vec::new()), Err(BuildError::Empty)));
    let bounded = EgressClass::new(Class::PersonGranted, "remote MCP servers").within("example.com");
    assert!(matches!(build(vec![bounded]), Err(BuildError::Malformed { .. })), "a person-granted class takes no bound");
}

/// An operator's loopback entry is reached over plain http on its port, and only there: refused before it is set, on
/// another port, and over https (a loopback entry is plain or nothing). Health says the class, its bound and the
/// loopback port, never a site, and a reload adding a host shows as its count. SEEN RED with a request's http admitted
/// on the remote list, and with the site named on Health.
#[tokio::test(flavor = "multi_thread")]
async fn an_operators_loopback_entry_is_plain_http_on_its_port_and_said_on_health() {
    let pki = pki(&[NAME]);
    let (w, hosts) = configured_world(&pki);
    let accepted = serve_plain(&w.net, V4, 8080, "cached");
    let url = &format!("http://{LO}:8080/v1");
    let before = w.client.send(get(url)).await;
    let Outcome::Refused(refused @ Refused::NotHttps { .. }) = before else { panic!("{before:?}") };
    assert!(refused.fix().contains("loopback = true on"), "the fix names the entry: {}", refused.fix());
    assert_eq!(hosts.said(), ["operator-configured within atlassian.net: 0 hosts"]);

    hosts.set(vec![RunTime::loopback(8080, "the instance's own cache")]).expect("configured");
    let (status, body) = answered(w.client.send(get(url)).await);
    assert_eq!((status, &body[..]), (StatusCode::OK, &b"cached"[..]));
    let elsewhere = w.client.send(get(&format!("http://{LO}:8081/"))).await;
    assert!(matches!(elsewhere, Outcome::Refused(Refused::NotHttps { .. })), "{elsewhere:?}");
    let tls = w.client.send(get(&format!("https://{LO}:8080/"))).await;
    assert!(matches!(tls, Outcome::Refused(Refused::NotListed { .. })), "a loopback entry is plain: {tls:?}");
    assert_eq!(accepted.load(Ordering::SeqCst), 1);
    assert_eq!(w.dial.dialled(), vec![format!("{V4}:8080")], "by address, never the resolver's word");

    let site = RunTime::new(Class::OperatorConfigured, Egress::new("acme.atlassian.net", "the site"));
    hosts.set(vec![site, RunTime::loopback(8080, "the instance's own cache")]).expect("reloaded");
    let said = hosts.said();
    assert_eq!(
        said,
        ["operator-configured within atlassian.net: 1 host", "operator-configured: loopback http on :8080"]
    );
    assert!(said.iter().all(|line| !line.contains("acme")), "never the site: {said:?}");
}

/// A redirect never reaches loopback: a listed vendor sending the client to the configured loopback entry is refused by
/// name, and the loopback is never dialled. SEEN RED with a redirect admitted as a request's first URL is.
#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_never_reaches_a_loopback_entry() {
    let pki = pki(&[NAME]);
    let (w, hosts) = configured_world(&pki);
    hosts.set(vec![RunTime::loopback(8080, "the instance's own cache")]).expect("configured");
    let accepted = serve_plain(&w.net, V4, 8080, "cached");
    let _vendor = serve(&w.net, 443, &pki, |_| redirect(&format!("http://{LO}:8080/v1")));
    let refused = w.client.send(get(&format!("https://{NAME}/"))).await;
    assert!(matches!(refused, Outcome::Refused(Refused::RedirectOffList { .. })), "{refused:?}");
    assert_eq!(accepted.load(Ordering::SeqCst), 0);
    assert_eq!(w.dial.dialled(), vec![format!("{NAME}:443")]);
}

/// Only an operator's config sets loopback, and only to the loopback host: a person-granted loopback and a loopback
/// entry naming another host are each refused by name, and the set changes nothing.
#[test]
fn loopback_is_an_operators_entry_to_its_own_host_alone() {
    let pki = pki(&[NAME]);
    let clock = ManualClock::new();
    let dial: Arc<dyn Dial> = Arc::new(crate::TcpDial);
    let classes = vec![
        EgressClass::new(Class::PersonGranted, "remote MCP servers"),
        EgressClass::new(Class::OperatorConfigured, "the local cache"),
    ];
    let (client, hosts) =
        Client::with_dial_classes(Vec::new(), classes, roots(&pki), dial, clock.clock()).expect("a client");
    let mut granted = RunTime::loopback(8080, "the person said so");
    granted.class = Class::PersonGranted;
    let mut elsewhere = RunTime::loopback(8080, "an address");
    elsewhere.entry.host = "192.0.2.1".into();
    let refused = hosts.set(vec![granted, elsewhere, RunTime::loopback(0, "no port")]).expect_err("refused");
    assert_eq!(refused.len(), 3, "{refused:?}");
    assert!(refused[0].contains("person-granted host is never loopback"), "{}", refused[0]);
    assert!(refused[1].contains(&format!("names {LO}")), "{}", refused[1]);
    assert!(refused[2].contains("port is 0"), "{}", refused[2]);
    assert!(client.run_time().is_empty(), "the refused set changed nothing");
}

/// A loopback entry is dialled at 127.0.0.1 and then ::1, never by name: an instance listening on ::1 alone is reached
/// once the first refuses. SEEN RED with `localhost` handed to the dial.
#[tokio::test(flavor = "multi_thread")]
async fn a_loopback_entry_is_dialled_by_its_addresses_in_turn() {
    let pki = pki(&[NAME]);
    let (w, hosts) = configured_world(&pki);
    hosts.set(vec![RunTime::loopback(8080, "the instance's own cache")]).expect("configured");
    let accepted = serve_plain(&w.net, V6, 8080, "cached");
    let (status, body) = answered(w.client.send(get(&format!("http://{LO}:8080/v1"))).await);
    assert_eq!((status, &body[..]), (StatusCode::OK, &b"cached"[..]));
    assert_eq!(accepted.load(Ordering::SeqCst), 1);
    assert_eq!(w.dial.dialled(), vec![format!("{V4}:8080"), format!("{V6}:8080")]);
}

/// E's nits on the loopback head (m/87146): a name that merely begins `localhost` is told only to use https, since no
/// loopback entry admits it; and a loopback with nothing listening says each address's refusal, 127.0.0.1's first.
#[tokio::test(flavor = "multi_thread")]
async fn a_loopback_refusal_names_the_right_host_and_every_address() {
    let pki = pki(&[NAME]);
    let (w, hosts) = configured_world(&pki);
    let near = w.client.send(get(&format!("http://{LO}.example.com/"))).await;
    let Outcome::Refused(refused @ Refused::NotHttps { .. }) = near else { panic!("{near:?}") };
    assert!(!refused.fix().contains("loopback"), "{}", refused.fix());
    hosts.set(vec![RunTime::loopback(8080, "the instance's own cache")]).expect("configured");
    let none = w.client.send(get(&format!("http://{LO}:8080/"))).await;
    let Outcome::NotSent { why } = &none else { panic!("{none:?}") };
    let (v4, v6) = (why.find(&format!("{V4}:")), why.find(&format!("{V6}:")));
    assert!(v4.is_some() && v6.is_some() && v4 < v6, "both refusals, the v4 address's first: {why}");
}
