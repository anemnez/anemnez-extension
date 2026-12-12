//! The stream face's rows (CONNECTOR.md §5a), each against a TLS server on SimNet with a CA of its own: never a live
//! vendor, never a port, never a sleep. Every bound runs on a ManualClock.

use std::future::Future;
use std::sync::Mutex;

use anemnez_sim::net::{SimNet, SimStream};
use futures_util::{SinkExt, StreamExt};
use http::HeaderValue;
use http::header::{CONTENT_LENGTH, HOST, TRANSFER_ENCODING, UPGRADE};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{Request as Upgrade, Response as Upgraded};

use super::*;
use crate::tests::{NAME, Pki, acceptor, granted, granted_world, ok, pki, redirect, serve, within, world};

/// The vendor's side of one open stream.
type Vendor = WebSocketStream<tokio_rustls::server::TlsStream<SimStream>>;

/// What the vendor's side saw: the upgrade's headers, and every message read after it, said as text.
#[derive(Default)]
struct Saw {
    upgrade: Mutex<Vec<(String, String)>>,
    read: Mutex<Vec<String>>,
}

impl Saw {
    fn upgrade(&self) -> Vec<(String, String)> {
        self.upgrade.lock().map(|u| u.clone()).unwrap_or_default()
    }

    fn read(&self) -> Vec<String> {
        self.read.lock().map(|r| r.clone()).unwrap_or_default()
    }

    fn note(&self, message: &Message) {
        if let Ok(mut read) = self.read.lock() {
            read.push(match message {
                Message::Text(text) => format!("text {}", text.as_str()),
                Message::Ping(_) => "ping".into(),
                Message::Pong(_) => "pong".into(),
                Message::Binary(_) => "binary".into(),
                Message::Close(_) => "close".into(),
                Message::Frame(_) => "frame".into(),
            });
        }
    }
}

/// A WebSocket server at `NAME:port` on `net`: it accepts one upgrade, records its headers, then runs `script`.
fn serve_ws<F, Fut>(net: &SimNet, port: u16, pki: &Pki, script: F) -> Arc<Saw>
where
    F: FnOnce(Vendor, Arc<Saw>) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let acceptor = acceptor(pki);
    let server = net.host(&format!("{NAME}-{port}"), "vendor");
    let mut listener = server.listen(&format!("{NAME}:{port}")).expect("a listener");
    let saw = Arc::new(Saw::default());
    let seen = Arc::clone(&saw);
    tokio::spawn(async move {
        let _server = server;
        let Ok(stream) = listener.accept().await else { return };
        let Ok(tls) = acceptor.accept(stream).await else { return };
        let headers = Arc::clone(&seen);
        #[expect(clippy::result_large_err, reason = "tungstenite's callback returns its own ErrorResponse")]
        let record = move |upgrade: &Upgrade, upgraded: Upgraded| {
            if let Ok(mut h) = headers.upgrade.lock() {
                for (name, value) in upgrade.headers() {
                    h.push((name.as_str().to_owned(), value.to_str().unwrap_or("?").to_owned()));
                }
            }
            Ok(upgraded)
        };
        let Ok(ws) = tokio_tungstenite::accept_hdr_async(tls, record).await else { return };
        script(ws, seen).await;
    });
    saw
}

/// Read the client's next message on the vendor's side, noting it.
async fn hear(ws: &mut Vendor, saw: &Saw) -> Option<Message> {
    let message = ws.next().await?.ok()?;
    saw.note(&message);
    Some(message)
}

/// A URL, and what its refusal must be.
type Case = (String, fn(&Refused) -> bool);

fn open(url: String) -> StreamRequest {
    StreamRequest { url, headers: HeaderMap::new(), bound: Duration::from_secs(5), max_frame: 1024 }
}

fn wss(port: u16, path: &str) -> String {
    format!("wss://{NAME}:{port}{path}")
}

/// The open stream, or a panic naming what opening did instead.
fn opened(opening: Opening) -> Stream {
    match opening {
        Opening::Open(stream) => stream,
        other @ (Opening::Refused(_) | Opening::NotOpened { .. } | Opening::Unclear { .. }) => {
            panic!("not opened: {other:?}")
        }
    }
}

/// [a-stream-opens-only-to-a-listed-host]: off the list, not wss, an IP literal or userinfo are each refused by name
/// before any dial.
#[tokio::test(flavor = "multi_thread")]
async fn a_stream_off_the_list_or_not_wss_is_refused_before_any_dial() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let cases: [Case; 6] = [
        (
            "wss://wss-backup.vendor.test/link".into(),
            |r| matches!(r, Refused::NotListed { host, port: 443 } if host == "wss-backup.vendor.test"),
        ),
        (wss(8443, "/"), |r| matches!(r, Refused::NotListed { port: 8443, .. })),
        (format!("ws://{NAME}/"), |r| matches!(r, Refused::NotWss { .. })),
        (format!("https://{NAME}/"), |r| matches!(r, Refused::NotWss { .. })),
        ("wss://192.0.2.1/".into(), |r| matches!(r, Refused::IpLiteral { .. })),
        (format!("wss://u:p@{NAME}/"), |r| matches!(r, Refused::Userinfo)),
    ];
    for (url, is) in cases {
        match w.client.stream(open(url.clone())).await {
            Opening::Refused(refused) => {
                assert!(is(&refused), "{url}: refused as {refused:?}");
                assert!(!refused.fix().is_empty(), "{url}: a refusal says its fix");
            }
            other @ (Opening::Open(_) | Opening::NotOpened { .. } | Opening::Unclear { .. }) => {
                panic!("{url}: not refused: {other:?}")
            }
        }
    }
    assert!(w.dial.dialled().is_empty(), "nothing dialled: {:?}", w.dial.dialled());
}

/// [a-stream-opens-only-to-a-listed-host]: the handshake follows no redirect, even to a listed URL.
#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_to_the_upgrade_is_refused_never_followed() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let served = serve(&w.net, 443, &pki, |_| redirect("wss://api.vendor.test/elsewhere"));
    let opening = w.client.stream(open(wss(443, "/link"))).await;
    assert!(matches!(opening, Opening::Refused(Refused::RedirectUnfollowable { .. })), "{opening:?}");
    assert_eq!(served.accepted.load(Ordering::SeqCst), 1, "one connection: the redirect was not followed");
    assert_eq!(w.dial.dialled().len(), 1, "{:?}", w.dial.dialled());
}

/// An upgrade answered with anything but 101 (or a redirect) is NotOpened, and certain: nothing is held.
#[tokio::test(flavor = "multi_thread")]
async fn an_upgrade_answered_without_switching_is_not_opened() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    serve(&w.net, 443, &pki, |_| ok("no sockets here"));
    let opening = w.client.stream(open(wss(443, "/link"))).await;
    assert!(matches!(&opening, Opening::NotOpened { why } if why.contains("200")), "{opening:?}");
}

/// Bounded opening: an upgrade written and never answered is Unclear at the bound, on the injected clock.
#[tokio::test(flavor = "multi_thread")]
async fn an_upgrade_never_answered_is_unclear_at_the_bound() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let served = serve(&w.net, 443, &pki, |_| String::new());
    let after_read = async {
        served.read.notified().await;
        w.clock.advance(Duration::from_secs(10)).await
    };
    let (opening, fired) = tokio::join!(w.client.stream(open(wss(443, "/link"))), after_read);
    assert!(matches!(opening, Opening::Unclear { .. }), "a written upgrade unanswered is Unclear: {opening:?}");
    assert_eq!(fired.len(), 1, "one bound, fired once: {fired:?}");
}

/// Bounded opening: a dial that never connects is NotOpened at the bound: no upgrade byte went out.
#[tokio::test(flavor = "multi_thread")]
async fn a_dial_that_never_connects_is_not_opened_at_the_bound() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    serve(&w.net, 443, &pki, |_| ok("unreachable"));
    w.net.partition("connector", &format!("{NAME}-443"));
    let (opening, _) = w
        .clock
        .run_until(w.client.stream(open(wss(443, "/link"))), Duration::from_secs(10))
        .await
        .expect("the bound fires on the clock");
    assert!(matches!(opening, Opening::NotOpened { .. }), "{opening:?}");
}

/// The caller's headers reach the upgrade; the upgrade's own are the face's, never overridden by the caller.
#[tokio::test(flavor = "multi_thread")]
async fn the_upgrade_carries_the_callers_headers_never_its_own_framing() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let saw = serve_ws(&w.net, 443, &pki, |mut ws, _| async move {
        let _ = ws.close(None).await;
    });
    let mut request = open(wss(443, "/link?ticket=t1"));
    request.headers.insert("x-vendor-key", HeaderValue::from_static("k"));
    request.headers.insert(HOST, HeaderValue::from_static("evil.test"));
    request.headers.insert(UPGRADE, HeaderValue::from_static("h2c"));
    request.headers.insert(TRANSFER_ENCODING, HeaderValue::from_static("chunked"));
    request.headers.insert(CONTENT_LENGTH, HeaderValue::from_static("7"));
    let mut stream = opened(w.client.stream(request).await);
    let _ = within(&w.clock, "the stream's next frame", stream.next()).await;
    let headers = saw.upgrade();
    let values = |name: &str| headers.iter().filter(|(n, _)| n == name).map(|(_, v)| v.clone()).collect::<Vec<_>>();
    assert_eq!(values("x-vendor-key"), ["k"], "{headers:?}");
    assert_eq!(values("host"), [NAME], "the face's Host, once: {headers:?}");
    assert_eq!(values("upgrade"), ["websocket"], "the face's Upgrade, once: {headers:?}");
    assert!(values("transfer-encoding").is_empty() && values("content-length").is_empty(), "no framing: {headers:?}");
}

/// What it carries: a ping is answered by the face and counted as progress, text flows both ways, and the vendor's
/// close is said, and said again on every read after.
#[tokio::test(flavor = "multi_thread")]
async fn text_flows_both_ways_a_ping_is_answered_and_a_close_is_said() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let (done, finished) = tokio::sync::oneshot::channel();
    let saw = serve_ws(&w.net, 443, &pki, |mut ws, saw| async move {
        let _ = ws.send(Message::Ping(b"p".to_vec().into())).await;
        let _ = ws.send(Message::text("hello")).await;
        // The pong the face answered with, then the client's own text.
        hear(&mut ws, &saw).await;
        hear(&mut ws, &saw).await;
        let _ = ws.close(None).await;
        let _ = done.send(());
    });
    let mut stream = opened(w.client.stream(open(wss(443, "/link"))).await);
    assert_eq!(
        within(&w.clock, "the stream's next frame", stream.next()).await,
        Frame::Progress,
        "a ping in is progress"
    );
    assert_eq!(within(&w.clock, "the stream's next frame", stream.next()).await, Frame::Text("hello".into()));
    within(&w.clock, "the send", stream.send("ack".into())).await.expect("sent");
    let closed = within(&w.clock, "the stream's next frame", stream.next()).await;
    assert!(matches!(&closed, Frame::Closed { why } if why.contains("closed by the vendor")), "{closed:?}");
    assert_eq!(within(&w.clock, "the stream's next frame", stream.next()).await, closed, "over, and said again");
    assert!(stream.send("late".into()).await.is_err(), "nothing is sent on a stream that is over");
    within(&w.clock, "the vendor's script", finished).await.expect("the vendor's script ran");
    assert_eq!(saw.read(), ["pong", "text ack"], "the face answered the ping, then sent the caller's text");
}

/// A frame in past `max_frame` ends the stream as TooLarge; one out past it is refused and nothing is written.
#[tokio::test(flavor = "multi_thread")]
async fn a_frame_past_max_frame_is_too_large_either_way() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let (heard, after) = tokio::sync::oneshot::channel();
    let (done, finished) = tokio::sync::oneshot::channel();
    let saw = serve_ws(&w.net, 443, &pki, |mut ws, saw| async move {
        hear(&mut ws, &saw).await;
        let _ = heard.send(());
        let _ = ws.send(Message::text("x".repeat(2048))).await;
        // Whatever the client does after the oversized frame (a close, or nothing), the script ends here.
        hear(&mut ws, &saw).await;
        let _ = done.send(());
    });
    let mut stream = opened(w.client.stream(open(wss(443, "/link"))).await);
    let refused = stream.send("y".repeat(2048)).await;
    assert!(matches!(&refused, Err(why) if why.contains("max_frame")), "{refused:?}");
    within(&w.clock, "the send", stream.send("small".into())).await.expect("sent");
    within(&w.clock, "the vendor hearing the small one", after).await.expect("the vendor heard the small one");
    let frame = within(&w.clock, "the stream's next frame", stream.next()).await;
    assert!(matches!(frame, Frame::TooLarge { .. }), "{frame:?}");
    assert_eq!(within(&w.clock, "the stream's next frame", stream.next()).await, frame, "over, and said again");
    drop(stream);
    within(&w.clock, "the vendor's script", finished).await.expect("the vendor's script ran");
    let read = saw.read();
    assert_eq!(read.first().map(String::as_str), Some("text small"), "{read:?}");
    assert!(!read.iter().any(|m| m.starts_with("text y")), "the oversized send never went out: {read:?}");
}

/// J's should revoke-reaches-open-streams (m/84083): a stream opened to a granted host ends `Closed` once a set drops
/// the host, even while its read is waiting on a vendor that keeps the socket open, and nothing more is sent on it.
/// E's nit revoked-closes-the-socket (m/84089): the vendor sees the connection end at the revoke, while the caller
/// still holds the stream. SEEN RED with the grant checked at open only, and with the socket kept until the drop.
#[tokio::test(flavor = "multi_thread")]
async fn a_stream_to_a_host_no_longer_granted_ends_while_it_waits() {
    let pki = pki(&[NAME]);
    let (w, hosts) = granted_world(&pki);
    hosts.set(vec![granted(NAME)]).expect("granted");
    let (done, peer_closed) = tokio::sync::oneshot::channel();
    serve_ws(&w.net, 443, &pki, |mut ws, saw| async move {
        let _ = ws.send(Message::text("hello")).await;
        // Keeps the socket open, saying nothing more, until the client goes.
        while hear(&mut ws, &saw).await.is_some() {}
        let _ = done.send(());
    });
    let mut stream = opened(w.client.stream(open(wss(443, "/link"))).await);
    assert_eq!(within(&w.clock, "the first frame", stream.next()).await, Frame::Text("hello".into()));
    let (closed, ()) = within(&w.clock, "the read the revocation ends", async {
        tokio::join!(stream.next(), async { hosts.set(Vec::new()).expect("revoked") })
    })
    .await;
    assert!(matches!(&closed, Frame::Closed { why } if why.contains("no longer granted")), "{closed:?}");
    assert_eq!(within(&w.clock, "the next frame", stream.next()).await, closed, "over, and said again");
    assert!(stream.send("late".into()).await.is_err(), "nothing is sent on a revoked stream");
    within(&w.clock, "the vendor seeing the connection end", peer_closed).await.expect("the vendor's read ended");
    drop(stream);
}
