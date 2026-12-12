//! Hosts chosen at run time (contract 28; ergon:M/egress-person-granted): a person's grant or an operator's config sets
//! them through the one writer, and every clone of the one client admits them at its next request.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use anemnez_clock::ManualClock;
use http::{HeaderMap, Method, StatusCode};

use crate::tests::{
    NAME, SimDial, World, answered, granted, granted_world, ok, pki, read_head, redirect, roots, serve,
};
use crate::{
    BuildError, Class, Client, Dial, EGRESS_CLASS_UNDECLARED, Egress, EgressClass, Hosts, Outcome, Refused, Request,
    RunTime,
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

/// A world whose client lists `NAME` on 443 and declares the operator-configured class bound within atlassian.net
/// (artichoke's and Jira's shape), and its one writer.
fn configured_world(pki: &crate::tests::Pki) -> (World, Hosts) {
    let net = anemnez_sim::net::SimNet::new();
    let clock = ManualClock::new();
    let dial = Arc::new(SimDial::on(&net));
    let as_dial: Arc<dyn Dial> = Arc::clone(&dial) as Arc<dyn Dial>;
    let classes = vec![EgressClass::new(Class::OperatorConfigured, "the site's API").within("atlassian.net")];
    let list = vec![Egress::new(NAME, "the rows' vendor")];
    let (client, hosts) = Client::with_dial_classes(list, classes, roots(pki), as_dial, clock.clock()).expect("client");
    (World { net, clock, dial, client }, hosts)
}

/// A plain HTTP server at the loopback host's `port` on `net` (a SimNet name, never the host's own), answering every
/// request `ok(body)`: the instance's own cache.
fn serve_plain(net: &anemnez_sim::net::SimNet, port: u16, body: &'static str) -> Arc<std::sync::atomic::AtomicUsize> {
    let server = net.host(&format!("{LO}-{port}"), "self");
    let mut listener = server.listen(&format!("{LO}:{port}")).expect("a listener");
    let accepted = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = Arc::clone(&accepted);
    tokio::spawn(async move {
        let _server = server;
        while let Ok(mut stream) = listener.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                // A TLS hello (its first byte 0x16) is no plain request: closed at once, so a client wrongly speaking
                // TLS here fails by name instead of waiting on a bound the row's clock never passes.
                let mut first = [0_u8; 1];
                if !matches!(tokio::io::AsyncReadExt::read(&mut stream, &mut first).await, Ok(1)) || first[0] == 0x16 {
                    return;
                }
                if read_head(&mut stream).await.is_some() {
                    let _ = tokio::io::AsyncWriteExt::write_all(&mut stream, ok(body).as_bytes()).await;
                    let _ = tokio::io::AsyncWriteExt::shutdown(&mut stream).await;
                }
            });
        }
    });
    accepted
}

/// An operator's loopback entry is reached over plain http on its port, and only there: refused before it is set, on
/// another port, and over https (a loopback entry is plain or nothing). Health says the class, its bound and the
/// loopback port, never a site, and a reload adding a host shows as its count. SEEN RED with a request's http admitted
/// on the remote list, and with the site named on Health.
#[tokio::test(flavor = "multi_thread")]
async fn an_operators_loopback_entry_is_plain_http_on_its_port_and_said_on_health() {
    let pki = pki(&[NAME]);
    let (w, hosts) = configured_world(&pki);
    let accepted = serve_plain(&w.net, 8080, "cached");
    let url = &format!("http://{LO}:8080/v1");
    let before = w.client.send(get(url)).await;
    assert!(matches!(before, Outcome::Refused(Refused::NotHttps { .. })), "{before:?}");
    assert_eq!(hosts.said(), ["operator-configured within atlassian.net: 0 hosts"]);

    hosts.set(vec![RunTime::loopback(8080, "the instance's own cache")]).expect("configured");
    let (status, body) = answered(w.client.send(get(url)).await);
    assert_eq!((status, &body[..]), (StatusCode::OK, &b"cached"[..]));
    let elsewhere = w.client.send(get(&format!("http://{LO}:8081/"))).await;
    assert!(matches!(elsewhere, Outcome::Refused(Refused::NotHttps { .. })), "{elsewhere:?}");
    let tls = w.client.send(get(&format!("https://{LO}:8080/"))).await;
    assert!(matches!(tls, Outcome::Refused(Refused::NotListed { .. })), "a loopback entry is plain: {tls:?}");
    assert_eq!(accepted.load(Ordering::SeqCst), 1);
    assert_eq!(w.dial.dialled(), vec![format!("{LO}:8080")]);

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
    let accepted = serve_plain(&w.net, 8080, "cached");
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
