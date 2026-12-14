//! The test face as a product takes it (M m/96026): a fake vendor built from `testing` alone, on anemnez-sim's network
//! under the vendor's name, is reached through the real door, its certificate checked against that name, and the list
//! still decides before any dial.

use std::sync::Arc;
use std::time::Duration;

use anemnez_clock::ManualClock;
use anemnez_sim::net::SimNet;
use bytes::Bytes;
use http::{HeaderMap, Method};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::testing::{Pki, SimDial, acceptor, pki, roots};
use crate::{Class, Client, Dial, Egress, EgressClass, Outcome, Refused, Request, RunTime};

const GRANTED: &str = "remote.test";

/// A TLS vendor at `GRANTED:443` on `net`, presenting `leaf`'s certificate and answering each request "hi".
fn vendor(net: &SimNet, leaf: &Pki) {
    let tls = acceptor(leaf);
    let host = net.host("vendor", "vendor");
    let mut listener = host.listen(&format!("{GRANTED}:443")).expect("a listener");
    tokio::spawn(async move {
        let _host = host;
        while let Ok(stream) = listener.accept().await {
            let tls = tls.clone();
            tokio::spawn(async move {
                let Ok(mut stream) = tls.accept(stream).await else { return };
                let mut head = Vec::new();
                let mut chunk = [0_u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => head.extend_from_slice(&chunk[..n]),
                    }
                }
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nhi").await;
                let _ = stream.shutdown().await;
            });
        }
    });
}

/// A client with only the person-granted class and `GRANTED` granted on 443, trusting `trust`'s CA, on `net`.
fn granted_client(net: &SimNet, trust: &Pki) -> (Client, Arc<SimDial>) {
    let dial = Arc::new(SimDial::on(net));
    let as_dial: Arc<dyn Dial> = Arc::clone(&dial) as Arc<dyn Dial>;
    let class = EgressClass::new(Class::PersonGranted, "remote MCP servers the person grants");
    let (client, hosts) =
        Client::with_dial_classes(Vec::new(), vec![class], roots(trust), as_dial, ManualClock::new().clock())
            .expect("a client");
    hosts.set(vec![RunTime::new(Class::PersonGranted, Egress::new(GRANTED, "the row's vendor"))]).expect("granted");
    (client, dial)
}

fn get(url: &str) -> Request {
    Request {
        method: Method::GET,
        url: url.to_owned(),
        headers: HeaderMap::new(),
        body: Bytes::new(),
        bound: Duration::from_secs(30),
        max_body: 1024,
        credentials: Vec::new(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fake_built_from_the_face_alone_is_reached_through_the_real_door() {
    let (net, pki) = (SimNet::new(), pki(&[GRANTED]));
    vendor(&net, &pki);
    let (client, dial) = granted_client(&net, &pki);
    let outcome = client.send(get(&format!("https://{GRANTED}/x"))).await;
    assert!(
        matches!(&outcome, Outcome::Answered { status, body, .. } if status.is_success() && &body[..] == b"hi"),
        "{outcome:?}"
    );
    assert_eq!(dial.dialled(), vec![format!("{GRANTED}:443")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_leaf_naming_another_host_is_never_answered_through_the_face() {
    // Signed by the trusted CA, for another name: the name check, not the CA, refuses it.
    let (net, pki) = (SimNet::new(), pki(&["elsewhere.test"]));
    vendor(&net, &pki);
    let (client, dial) = granted_client(&net, &pki);
    let outcome = client.send(get(&format!("https://{GRANTED}/x"))).await;
    assert!(!matches!(outcome, Outcome::Answered { .. } | Outcome::AnsweredOverCap { .. }), "{outcome:?}");
    assert_eq!(dial.dialled(), vec![format!("{GRANTED}:443")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_never_granted_is_refused_before_any_dial() {
    let (net, pki) = (SimNet::new(), pki(&[GRANTED]));
    vendor(&net, &pki);
    let (client, dial) = granted_client(&net, &pki);
    let outcome = client.send(get("https://other.test/x")).await;
    assert!(
        matches!(&outcome, Outcome::Refused(Refused::NotListed { host, .. }) if host == "other.test"),
        "{outcome:?}"
    );
    assert!(dial.dialled().is_empty(), "dialled {:?}", dial.dialled());
}
