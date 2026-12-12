//! The streamed-response face's rows (D m/83283 (2)), each against a TLS server on SimNet with a CA of its own: never
//! a live vendor, never a port, never a sleep. Every bound runs on a ManualClock. A chunk is awaited plainly: `next` holds
//! its silence timer, which `within`'s `run_until` would fire, and the clock moves here only when a row moves it.

use anemnez_sim::net::SimNet;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Notify, mpsc};

use super::*;
use crate::tests::{
    NAME, Pki, V4, acceptor, configured_world, granted, granted_world, pki, read_head, serve, within, world,
};
use crate::{Io, RunTime};

/// What a row's server is told to say next: a chunk, or the body's end.
type Say = mpsc::UnboundedSender<Option<&'static str>>;

/// What the row's server saw of its one connection.
struct Vendor {
    say: Say,
    /// Rung once the request's head was read and the response's head written.
    headed: Arc<Notify>,
    /// Rung once the client's side of the connection closed.
    closed: Arc<Notify>,
}

/// An SSE server at `NAME:port` over TLS.
fn serve_sse(net: &SimNet, port: u16, pki: &Pki) -> Vendor {
    serve_sse_at(net, &format!("{NAME}:{port}"), Some(acceptor(pki)))
}

/// An SSE server at `at`, over TLS with `tls` or plain without: it reads one request's head, answers a chunked 200,
/// then writes each chunk it is told to, or ends the body; and it says when the client closes its side.
fn serve_sse_at(net: &SimNet, at: &str, tls: Option<tokio_rustls::TlsAcceptor>) -> Vendor {
    let server = net.host(&format!("vendor-{at}"), "vendor");
    let mut listener = server.listen(at).expect("a listener");
    let (say, mut told) = mpsc::unbounded_channel::<Option<&'static str>>();
    let (headed, closed) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let (head_rung, close_rung) = (Arc::clone(&headed), Arc::clone(&closed));
    tokio::spawn(async move {
        let _server = server;
        let Ok(stream) = listener.accept().await else { return };
        let mut tls: Box<dyn Io> = match tls {
            Some(acceptor) => match acceptor.accept(stream).await {
                Ok(tls) => Box::new(tls),
                Err(_) => return,
            },
            None => Box::new(stream),
        };
        if read_head(&mut tls).await.is_none() {
            return;
        }
        let mut chunk = [0_u8; 1024];
        let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n";
        if tls.write_all(head.as_bytes()).await.is_err() {
            return;
        }
        head_rung.notify_one();
        loop {
            tokio::select! {
                said = told.recv() => match said {
                    Some(Some(text)) => {
                        let framed = format!("{:x}\r\n{text}\r\n", text.len());
                        if tls.write_all(framed.as_bytes()).await.is_err() {
                            break;
                        }
                    }
                    Some(None) => {
                        let _ = tls.write_all(b"0\r\n\r\n").await;
                    }
                    None => break,
                },
                read = tls.read(&mut chunk) => if matches!(read, Ok(0) | Err(_)) {
                    break;
                },
            }
        }
        close_rung.notify_one();
    });
    Vendor { say, headed, closed }
}

const SILENCE: Duration = Duration::from_secs(30);

fn streamed(url: String) -> StreamedRequest {
    StreamedRequest {
        method: Method::POST,
        url,
        headers: HeaderMap::new(),
        body: Bytes::from_static(b"{\"jsonrpc\":\"2.0\"}"),
        bound: Duration::from_secs(5),
        silence: SILENCE,
        credentials: Vec::new(),
    }
}

fn url(port: u16, path: &str) -> String {
    format!("https://{NAME}:{port}{path}")
}

/// The open stream, or a panic naming what the wire did instead.
fn answering(answering: Answering) -> Box<Streaming> {
    match answering {
        Answering::Answering(streaming) => streaming,
        other @ (Answering::Refused(_) | Answering::NotSent { .. } | Answering::Unclear { .. }) => {
            panic!("not answering: {other:?}")
        }
    }
}

/// Chunks are said as they arrive, and a body that ends says so on every read after.
#[tokio::test(flavor = "multi_thread")]
async fn each_chunk_is_said_as_it_arrives_and_the_end_once_it_comes() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let vendor = serve_sse(&w.net, 443, &pki);
    let mut stream = answering(w.client.streamed(streamed(url(443, "/mcp"))).await);
    assert_eq!(stream.status(), StatusCode::OK);
    assert_eq!(stream.headers().get("content-type").map(|v| v.as_bytes()), Some(&b"text/event-stream"[..]));
    vendor.say.send(Some("data: one\n\n")).expect("said");
    assert_eq!(stream.next().await, Chunk::Data(Bytes::from_static(b"data: one\n\n")));
    vendor.say.send(Some("data: two\n\n")).expect("said");
    assert_eq!(stream.next().await, Chunk::Data(Bytes::from_static(b"data: two\n\n")));
    vendor.say.send(None).expect("ended");
    assert_eq!(stream.next().await, Chunk::Ended);
    assert_eq!(stream.next().await, Chunk::Ended, "over, and said again");
}

/// Bounded by progress, never by total time: a body that keeps saying something runs past many silences, and one that
/// falls silent is over at the bound, said again on every read, and its connection closed with no drop. SEEN RED with
/// the silence bound read as a total-time bound.
#[tokio::test(flavor = "multi_thread")]
async fn a_body_runs_while_it_progresses_and_is_over_once_it_falls_silent() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let vendor = serve_sse(&w.net, 443, &pki);
    let mut stream = answering(w.client.streamed(streamed(url(443, "/mcp"))).await);
    let nearly = SILENCE - Duration::from_secs(1);
    for _ in 0..5 {
        // Almost a silence passes, then a chunk: never Silent, whatever the total.
        let (chunk, ()) = tokio::join!(stream.next(), async {
            w.clock.advance(nearly).await;
            vendor.say.send(Some(": keepalive\n\n")).expect("said");
        });
        assert_eq!(chunk, Chunk::Data(Bytes::from_static(b": keepalive\n\n")));
    }
    let (chunk, _) = tokio::join!(stream.next(), w.clock.advance(SILENCE));
    assert!(matches!(&chunk, Chunk::Silent { why } if why.contains("said nothing for 30s")), "{chunk:?}");
    assert_eq!(stream.next().await, chunk, "over, and said again");
    within(&w.clock, "the vendor sees it closed, the stream still held", vendor.closed.notified()).await;
}

/// Dropping a stream closes its connection at once: a host drops it on drain, and nothing reads on.
#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_stream_closes_its_connection() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let vendor = serve_sse(&w.net, 443, &pki);
    let stream = answering(w.client.streamed(streamed(url(443, "/mcp"))).await);
    within(&w.clock, "the head written", vendor.headed.notified()).await;
    drop(stream);
    within(&w.clock, "the vendor sees it closed", vendor.closed.notified()).await;
}

/// The same door as a request: off the list, not https, or an IP literal is refused before any dial.
#[tokio::test(flavor = "multi_thread")]
async fn a_streamed_request_off_the_list_is_refused_before_any_dial() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    for (url, refused) in [
        (url(8443, "/"), "NotListed"),
        ("https://elsewhere.test/".to_owned(), "NotListed"),
        (format!("http://{NAME}/"), "NotHttps"),
        ("https://192.0.2.1/".to_owned(), "IpLiteral"),
    ] {
        let answering = w.client.streamed(streamed(url.clone())).await;
        assert!(
            matches!(&answering, Answering::Refused(r) if format!("{r:?}").starts_with(refused)),
            "{url}: {answering:?}"
        );
    }
    assert!(w.dial.dialled().is_empty(), "nothing dialled: {:?}", w.dial.dialled());
}

/// A request written and never answered with a head is Unclear at its bound, on the injected clock.
#[tokio::test(flavor = "multi_thread")]
async fn a_head_that_never_comes_is_unclear_at_the_bound() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let served = serve(&w.net, 443, &pki, |_| String::new());
    let after_read = async {
        served.read.notified().await;
        w.clock.advance(Duration::from_secs(10)).await
    };
    let (answering, fired) = tokio::join!(w.client.streamed(streamed(url(443, "/"))), after_read);
    assert!(matches!(answering, Answering::Unclear { .. }), "{answering:?}");
    assert_eq!(fired.len(), 1, "one bound, fired once: {fired:?}");
}

/// J's should revoke-reaches-open-streams (m/84083): a streamed body from a granted host is over once a set drops the
/// host, even while its read waits on a vendor still sending nothing, and its connection closes with the stream held.
/// SEEN RED with the grant checked at open only.
#[tokio::test(flavor = "multi_thread")]
async fn a_streamed_body_from_a_host_no_longer_granted_ends_and_closes() {
    let pki = pki(&[NAME]);
    let (w, hosts) = granted_world(&pki);
    hosts.set(vec![granted(NAME)]).expect("granted");
    let vendor = serve_sse(&w.net, 443, &pki);
    let mut stream = answering(w.client.streamed(streamed(url(443, "/mcp"))).await);
    vendor.say.send(Some("data: one\n\n")).expect("said");
    assert_eq!(stream.next().await, Chunk::Data(Bytes::from_static(b"data: one\n\n")));
    let (chunk, ()) = within(&w.clock, "the read the revocation ends", async {
        tokio::join!(stream.next(), async { hosts.set(Vec::new()).expect("revoked") })
    })
    .await;
    assert!(matches!(&chunk, Chunk::Broke { why } if why.contains("no longer granted")), "{chunk:?}");
    assert_eq!(stream.next().await, chunk, "over, and said again");
    within(&w.clock, "the vendor sees it closed, the stream still held", vendor.closed.notified()).await;
}

/// E's should streamed-loopback-has-no-row (m/87043): a streamed body from an operator's loopback entry (artichoke's
/// object tier) is read over plain http at its address, and is over once a set drops the entry, its connection closed
/// with the stream held. SEEN RED with a streamed request admitted as https alone.
#[tokio::test(flavor = "multi_thread")]
async fn a_streamed_body_from_a_loopback_entry_ends_once_the_entry_is_dropped() {
    let pki = pki(&[NAME]);
    let (w, hosts) = configured_world(&pki);
    hosts.set(vec![RunTime::loopback(8080, "the instance's own object store")]).expect("configured");
    let vendor = serve_sse_at(&w.net, &format!("{V4}:8080"), None);
    let url = format!("http://{}:8080/objects", crate::EGRESS_LOOPBACK_HOST);
    let mut stream = answering(w.client.streamed(streamed(url)).await);
    vendor.say.send(Some("chunk one")).expect("said");
    assert_eq!(stream.next().await, Chunk::Data(Bytes::from_static(b"chunk one")));
    let (chunk, ()) = within(&w.clock, "the read the dropped entry ends", async {
        tokio::join!(stream.next(), async { hosts.set(Vec::new()).expect("dropped") })
    })
    .await;
    assert!(matches!(&chunk, Chunk::Broke { why } if why.contains("no longer granted")), "{chunk:?}");
    within(&w.clock, "the loopback sees it closed, the stream still held", vendor.closed.notified()).await;
}
