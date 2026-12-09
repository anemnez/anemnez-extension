//! The stream host's rows: a scripted vendor on SimNet with its own CA (never Slack, never a port), every bound on a
//! ManualClock, never a sleep. The machine's own transitions are proven in anemnez-connector; these prove the host runs
//! it as the machine says: an envelope kept once and acked on its own socket, a handover with no gap, a stuck append
//! failed inside the keep's bound and never acked, a refusal held until cleared, silence closing a socket, and stop.
//! A row waits only on events, through the clock's one bounded wait (SHARED row 5), so a broken host fails it by name.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;

use anemnez_clock::{Backoff, ManualClock, Woke};
use anemnez_sim::net::{SimNet, SimStream};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::Notify;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

use super::*;
use crate::tests::{NAME, Pki, acceptor, pki, world};

const SEC: Duration = Duration::from_secs(1);

fn policy() -> StreamPolicy {
    StreamPolicy {
        ask_bound: SEC * 20,
        open_bound: SEC * 20,
        silence: SEC * 120,
        keep_bound: SEC * 2,
        backoff: Backoff { initial: SEC, factor: 2, max: SEC * 60, jitter_permille: 0 },
        seen: 100,
    }
}

/// The vendor's side of one socket.
type Socket = WebSocketStream<tokio_rustls::server::TlsStream<SimStream>>;

/// The scripted vendor: hands out URLs from a script, reads `env <id> <key> <body>` and `retire`, acks as `ack <id>`.
struct Scripted {
    urls: Mutex<VecDeque<Result<String, AskFailure>>>,
    asks: watch::Sender<usize>,
}

impl Scripted {
    fn of(urls: Vec<Result<String, AskFailure>>) -> Arc<Scripted> {
        Arc::new(Scripted { urls: Mutex::new(urls.into()), asks: watch::channel(0).0 })
    }
}

fn url(n: u32) -> Result<String, AskFailure> {
    Ok(format!("wss://{NAME}/link?ticket={n}"))
}

impl Vendor for Scripted {
    fn ask<'a>(&'a self, _client: &'a Client, _bound: Duration) -> Answer<'a, Result<String, AskFailure>> {
        let next = self.urls.lock().expect("the script").pop_front();
        self.asks.send_modify(|n| *n += 1);
        Box::pin(async move {
            match next {
                Some(answer) => answer,
                None => std::future::pending().await,
            }
        })
    }

    fn request(&self, url: String, bound: Duration) -> StreamRequest {
        StreamRequest { url, headers: http::HeaderMap::new(), bound, max_frame: 4096 }
    }

    fn read(&self, text: &str) -> Said {
        let mut words = text.splitn(4, ' ');
        match (words.next(), words.next(), words.next(), words.next()) {
            (Some("env"), Some(envelope), Some(key), body) => Said::Envelope {
                envelope: envelope.to_owned(),
                key: key.to_owned(),
                body: body.unwrap_or_default().to_owned(),
            },
            (Some("retire"), ..) => Said::Retiring,
            _ => Said::Other,
        }
    }

    fn ack(&self, envelope: &str) -> String {
        format!("ack {envelope}")
    }
}

/// An inbox in memory: each key held once, its appends counted, and named keys that never answer.
#[derive(Default)]
struct Memory {
    held: Mutex<BTreeMap<String, String>>,
    appends: watch::Sender<Vec<String>>,
    hang: Mutex<Vec<String>>,
}

impl Inbox for Memory {
    fn keep<'a>(&'a self, key: &'a str, body: &'a str) -> Answer<'a, Result<Held, String>> {
        let hangs = self.hang.lock().expect("the hangs").iter().any(|k| k == key);
        Box::pin(async move {
            // Counted when first polled, never when asked: the host builds its keep's timeout between the two, so a row
            // that advances the clock on this count always finds that timeout's deadline already set (M m/81748: one
            // advanced first, under load, set the deadline past the advance, and the row waited out nextest).
            self.appends.send_modify(|a| a.push(key.to_owned()));
            if hangs {
                return std::future::pending().await;
            }
            let mut held = self.held.lock().expect("the log");
            if held.contains_key(key) {
                Ok(Held::AlreadyHeld)
            } else {
                held.insert(key.to_owned(), body.to_owned());
                Ok(Held::New)
            }
        })
    }
}

/// A Socket Mode vendor at `NAME:443`: every socket it accepts is handed to the row, in order.
fn vendor_at(net: &SimNet, pki: &Pki) -> mpsc::UnboundedReceiver<Socket> {
    let acceptor = acceptor(pki);
    let server = net.host(&format!("{NAME}-443"), "vendor");
    let mut listener = server.listen(&format!("{NAME}:443")).expect("a listener");
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let _server = server;
        while let Ok(stream) = listener.accept().await {
            let acceptor = acceptor.clone();
            let tx = tx.clone();
            tokio::spawn(async move {
                let Ok(tls) = acceptor.accept(stream).await else { return };
                if let Ok(ws) = tokio_tungstenite::accept_async(tls).await {
                    let _ = tx.send(ws);
                }
            });
        }
    });
    rx
}

/// A host world: the vendor's sockets as they open, the host, its scripted vendor and inbox.
struct Bot {
    clock: ManualClock,
    sockets: mpsc::UnboundedReceiver<Socket>,
    host: StreamHost,
    vendor: Arc<Scripted>,
    inbox: Arc<Memory>,
    _net: SimNet,
}

fn bot(urls: Vec<Result<String, AskFailure>>) -> Bot {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let sockets = vendor_at(&w.net, &pki);
    let vendor = Scripted::of(urls);
    let inbox = Arc::new(Memory::default());
    let host = StreamHost::start(
        policy(),
        Arc::clone(&vendor) as Arc<dyn Vendor>,
        Arc::clone(&inbox) as Arc<dyn Inbox>,
        w.client.clone(),
        w.clock.clock(),
    );
    Bot { clock: w.clock, sockets, host, vendor, inbox, _net: w.net }
}

/// What `work` comes to, awaited through the clock's bounded wait on its own end: never a timer, and never firing
/// the host's own (its silence bound is a timer a real-time `run_until` would fire).
async fn within<T: Send + 'static>(
    clock: &ManualClock,
    what: &str,
    work: impl Future<Output = T> + Send + 'static,
) -> T {
    let slot = Arc::new(Mutex::new(None));
    let done = Arc::new(Notify::new());
    let (put, rung) = (Arc::clone(&slot), Arc::clone(&done));
    tokio::spawn(async move {
        let got = work.await;
        if let Ok(mut s) = put.lock() {
            *s = Some(got);
        }
        rung.notify_one();
    });
    clock
        .clock()
        .until_event(
            what,
            || {
                let done = Arc::clone(&done);
                async move {
                    done.notified().await;
                    Woke::Again
                }
            },
            || {
                let got = slot.lock().ok().and_then(|mut s| s.take());
                async move { got.ok_or("not yet") }
            },
        )
        .await
}

/// The host's state once `pick` finds it, on the host's own publication.
async fn until_seen<T>(clock: &ManualClock, host: &StreamHost, what: &str, pick: impl Fn(&Seen) -> Option<T>) -> T {
    until_watch(clock, what, host.seen(), pick).await
}

/// Until `watched` holds what `pick` finds.
async fn until_watch<V: Clone + std::fmt::Debug + Send + Sync, T>(
    clock: &ManualClock,
    what: &str,
    watched: watch::Receiver<V>,
    pick: impl Fn(&V) -> Option<T>,
) -> T {
    clock
        .clock()
        .until_event(
            what,
            || {
                let mut next = watched.clone();
                async move { if next.changed().await.is_ok() { Woke::Again } else { Woke::Closed } }
            },
            || {
                let now = watched.borrow().clone();
                let picked = pick(&now);
                async move { picked.ok_or(now) }
            },
        )
        .await
}

impl Bot {
    /// The next socket the vendor accepted.
    async fn socket(&mut self) -> Socket {
        let mut sockets = std::mem::replace(&mut self.sockets, mpsc::unbounded_channel().1);
        let (socket, back) = within(&self.clock, "the vendor's next socket", async move {
            let socket = sockets.recv().await;
            (socket, sockets)
        })
        .await;
        self.sockets = back;
        socket.expect("the vendor's listener is up")
    }

    /// Until the host is steady on a socket.
    async fn steady(&self) -> u64 {
        until_seen(&self.clock, &self.host, "the host steady on a socket", |s| match (&s.phase, s.live) {
            (Phase::Steady, Some(live)) => Some(live.socket),
            _ => None,
        })
        .await
    }
}

/// Send `text` on the vendor's side, then read its next text frame (or what ended it).
async fn say(clock: &ManualClock, socket: Socket, text: &str) -> Socket {
    let text = text.to_owned();
    within(clock, "the vendor's send", async move {
        let mut socket = socket;
        socket.send(Message::text(text)).await.expect("the vendor sends");
        socket
    })
    .await
}

/// The vendor's next text frame on `socket`, or `None` when it ended.
async fn hear(clock: &ManualClock, socket: Socket) -> (Socket, Option<String>) {
    within(clock, "the vendor hearing the host", async move {
        let mut socket = socket;
        loop {
            match socket.next().await {
                Some(Ok(Message::Text(text))) => return (socket, Some(text.as_str().to_owned())),
                Some(Ok(Message::Close(_)) | Err(_)) | None => return (socket, None),
                Some(Ok(_)) => {}
            }
        }
    })
    .await
}

/// An envelope is kept once by its key, then acked on its own socket.
#[tokio::test(flavor = "multi_thread")]
async fn an_envelope_is_kept_then_acked_on_its_socket() {
    let mut b = bot(vec![url(1)]);
    let socket = b.socket().await;
    b.steady().await;
    let socket = say(&b.clock, socket, "env e1 k1 hello").await;
    let (_socket, heard) = hear(&b.clock, socket).await;
    assert_eq!(heard.as_deref(), Some("ack e1"));
    assert_eq!(b.inbox.held.lock().expect("the log").get("k1").map(String::as_str), Some("hello"));
    assert_eq!(*b.inbox.appends.borrow(), ["k1"], "one append");
}

/// A retiring socket hands over with no gap: the new one opens before the old closes, and an envelope redelivered on
/// the new one is answered AlreadyHeld and acked there, kept once.
#[tokio::test(flavor = "multi_thread")]
async fn a_retiring_socket_hands_over_and_a_redelivery_is_kept_once() {
    let mut b = bot(vec![url(1), url(2)]);
    let first = b.socket().await;
    let one = b.steady().await;
    let first = say(&b.clock, first, "env e1 k1 hello").await;
    let (first, heard) = hear(&b.clock, first).await;
    assert_eq!(heard.as_deref(), Some("ack e1"));
    let first = say(&b.clock, first, "retire").await;
    let second = b.socket().await;
    let two = until_seen(&b.clock, &b.host, "the new socket in use", |s| {
        s.live.map(|l| l.socket).filter(|&n| n != one && matches!(s.phase, Phase::Steady))
    })
    .await;
    assert_ne!(one, two);
    let (_first, ended) = hear(&b.clock, first).await;
    assert_eq!(ended, None, "the old socket is closed once the new one opened");
    let second = say(&b.clock, second, "env e1b k1 hello").await;
    let (_second, heard) = hear(&b.clock, second).await;
    assert_eq!(heard.as_deref(), Some("ack e1b"), "the redelivery is acked on the socket it came on");
    assert_eq!(b.inbox.held.lock().expect("the log").len(), 1, "kept once");
}

/// An append that never answers fails inside the keep's bound (the inner bound, shorter) and is never acked; the
/// socket goes on, and the next envelope's ack is the next frame the vendor hears.
#[tokio::test(flavor = "multi_thread")]
async fn a_hung_append_fails_inside_the_keep_bound_and_is_never_acked() {
    let mut b = bot(vec![url(1)]);
    b.inbox.hang.lock().expect("the hangs").push("k2".into());
    let socket = b.socket().await;
    b.steady().await;
    let socket = say(&b.clock, socket, "env e2 k2 stuck").await;
    until_watch(&b.clock, "the hung append started", b.inbox.appends.subscribe(), |a| {
        a.iter().any(|k| k == "k2").then_some(())
    })
    .await;
    b.clock.advance(inner(policy().keep_bound)).await;
    until_seen(&b.clock, &b.host, "the failed keep said", |s| (s.said.total > 0).then(|| s.said.clone())).await;
    let socket = say(&b.clock, socket, "env e3 k3 next").await;
    let (_socket, heard) = hear(&b.clock, socket).await;
    assert_eq!(heard.as_deref(), Some("ack e3"), "no ack for the hung one came first");
}

/// A refused ask holds the machine Refused, asking nothing, until cleared; then it asks and opens.
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_ask_holds_until_cleared() {
    let refused = Err(AskFailure { why: "invalid_auth: the app token was revoked".into(), failure: Failure::Refused });
    let mut b = bot(vec![refused, url(1)]);
    until_seen(&b.clock, &b.host, "the machine refused", |s| matches!(s.phase, Phase::Refused { .. }).then_some(()))
        .await;
    assert_eq!(*b.vendor.asks.borrow(), 1, "asked once, never again while refused");
    b.host.cleared();
    let _socket = b.socket().await;
    b.steady().await;
    assert_eq!(*b.vendor.asks.borrow(), 2);
}

/// A socket silent past the machine's bound is closed and replaced: asked again, a new socket opened.
#[tokio::test(flavor = "multi_thread")]
async fn a_silent_socket_is_closed_and_replaced() {
    let mut b = bot(vec![url(1), url(2)]);
    let first = b.socket().await;
    let one = b.steady().await;
    b.clock.advance(policy().silence).await;
    // A lost socket waits out its backoff before asking again: advance exactly to it, by the machine's own state.
    let next = until_seen(&b.clock, &b.host, "the machine waiting to ask again", |s| {
        if let Phase::Idle { next } = s.phase { Some(next) } else { None }
    })
    .await;
    b.clock.advance(Duration::from_nanos(next.nanos().saturating_sub(b.clock.clock().now_host().nanos()))).await;
    let _second = b.socket().await;
    let two = until_seen(&b.clock, &b.host, "a new socket in use", |s| {
        s.live.map(|l| l.socket).filter(|&n| n != one && matches!(s.phase, Phase::Steady))
    })
    .await;
    assert_ne!(one, two);
    let (_first, ended) = hear(&b.clock, first).await;
    assert_eq!(ended, None, "the silent socket was closed");
}

/// Stop closes every socket and asks nothing more.
#[tokio::test(flavor = "multi_thread")]
async fn stop_closes_the_socket_and_asks_nothing_more() {
    let mut b = bot(vec![url(1), url(2)]);
    let socket = b.socket().await;
    b.steady().await;
    b.host.stop();
    until_seen(&b.clock, &b.host, "the host stopped", |s| matches!(s.phase, Phase::Stopped).then_some(())).await;
    let (_socket, ended) = hear(&b.clock, socket).await;
    assert_eq!(ended, None, "the socket was closed");
    assert_eq!(*b.vendor.asks.borrow(), 1, "nothing more was asked");
    let mut seen = b.host.seen();
    within(&b.clock, "the host's loop ending", async move { while seen.changed().await.is_ok() {} }).await;
}

/// A URL the vendor hands back for a host off the list is a refusal, never retried: asking again gets the same host.
#[tokio::test(flavor = "multi_thread")]
async fn a_url_off_the_list_holds_the_bot_refused() {
    let b = bot(vec![Ok("wss://wss-elsewhere.vendor.test/link".into()), url(1)]);
    let why = until_seen(&b.clock, &b.host, "the machine refused", |s| {
        if let Phase::Refused { why } = &s.phase { Some(why.clone()) } else { None }
    })
    .await;
    assert!(why.contains("wss-elsewhere.vendor.test"), "said with its fix: {why}");
    assert_eq!(*b.vendor.asks.borrow(), 1, "never asked again");
}

/// Every frame in is progress: a socket that hears from its vendor inside the silence bound stays the one in use.
#[tokio::test(flavor = "multi_thread")]
async fn a_frame_in_keeps_the_socket_alive() {
    let mut b = bot(vec![url(1), url(2)]);
    let socket = b.socket().await;
    let one = b.steady().await;
    let quarter = policy().silence / 4;
    let before = b.host.seen().borrow().live.map(|l| l.silent_at).expect("a live socket");
    b.clock.advance(quarter * 3).await;
    let socket = say(&b.clock, socket, "hello").await;
    until_seen(&b.clock, &b.host, "the frame counted as progress", |s| {
        s.live.filter(|l| l.socket == one && l.silent_at > before).map(|_| ())
    })
    .await;
    b.clock.advance(quarter * 3).await;
    let socket = say(&b.clock, socket, "env e4 k4 alive").await;
    let (_socket, heard) = hear(&b.clock, socket).await;
    assert_eq!(heard.as_deref(), Some("ack e4"), "the first socket is still the one in use");
    assert_eq!(*b.vendor.asks.borrow(), 1, "nothing asked again");
}

/// A Keep with no body held fails by name and never reaches the inbox: nothing is appended by the key, so a
/// redelivery is kept afresh rather than acked as AlreadyHeld over an empty body.
#[tokio::test(flavor = "multi_thread")]
async fn a_keep_with_no_body_fails_by_name_and_never_appends() {
    let clock = ManualClock::new();
    let inbox = Memory::default();
    let event = append(&inbox, &clock.clock(), 1, "e1".into(), "k1", None, SEC * 2).await;
    assert_eq!(event, Event::KeepFailed { socket: 1, envelope: "e1".into(), why: "no body held for this keep".into() });
    assert!(inbox.appends.borrow().is_empty(), "the inbox was never called");
    assert!(inbox.held.lock().expect("the log").is_empty());
}

/// What the host publishes of its sayings is bounded: the newest SAID_KEPT, and a count of all of them.
#[test]
fn the_sayings_kept_are_the_newest_and_bounded() {
    let mut said = Sayings::default();
    for n in 0..(SAID_KEPT + 36) {
        said.push(format!("say {n}"));
    }
    assert_eq!(said.newest.len(), SAID_KEPT);
    assert_eq!(said.total, (SAID_KEPT + 36) as u64);
    assert_eq!(said.newest.back().map(String::as_str), Some(format!("say {}", SAID_KEPT + 35).as_str()));
    assert_eq!(said.newest.front().map(String::as_str), Some("say 36"));
}
