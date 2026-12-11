//! Hosts chosen at run time (contract 28; ergon:M/egress-person-granted): a person's grant or an operator's config sets
//! them through the one writer, and every clone of the one client admits them at its next request.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use anemnez_clock::ManualClock;
use anemnez_sim::net::SimNet;
use http::{HeaderMap, Method, StatusCode};

use crate::tests::{NAME, Pki, SimDial, answered, ok, pki, roots, serve};
use crate::{
    BuildError, Class, Client, Dial, EGRESS_CLASS_UNDECLARED, Egress, EgressClass, Hosts, Outcome, Refused, Request,
    RunTime,
};

/// A client with no fixed list, only the person-granted class: agora's shape. Its writer, and the net.
fn granted_world(trust: &Pki) -> (SimNet, ManualClock, Arc<SimDial>, Client, Hosts) {
    let net = SimNet::new();
    let clock = ManualClock::new();
    let dial = Arc::new(SimDial::on(&net));
    let as_dial: Arc<dyn Dial> = Arc::clone(&dial) as Arc<dyn Dial>;
    let class = EgressClass::new(Class::PersonGranted, "remote MCP servers the person grants");
    let (client, hosts) =
        Client::with_dial_classes(Vec::new(), vec![class], roots(trust), as_dial, clock.clock()).expect("a client");
    (net, clock, dial, client, hosts)
}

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

fn granted(host: &str) -> RunTime {
    RunTime::new(Class::PersonGranted, Egress::new(host, "the person granted it on its card"))
}

/// A host is refused before it is granted, answered once the one writer sets it (through a clone made before the
/// grant), and refused again once a later set leaves it out: the list is what was last granted, never more. SEEN RED
/// with admission reading the manifest's list only.
#[tokio::test(flavor = "multi_thread")]
async fn a_granted_host_is_admitted_by_every_clone_and_a_revoked_one_is_refused() {
    let pki = pki(&[NAME]);
    let (net, _clock, dial, client, hosts) = granted_world(&pki);
    let served = serve(&net, 443, &pki, |_| ok("granted"));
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
