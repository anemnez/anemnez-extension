//! An upload's rows (F's ask, ergon:M/connector-host-file-request-body): a file sent as a request's body in frames,
//! against a store on SimNet that reads each body whole and hands it back. Never a live store, never a port, never a
//! sleep: the silence bound runs on a ManualClock.

use std::time::Duration;

use anemnez_sim::net::SimNet;
use http::{Method, StatusCode};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio_rustls::TlsAcceptor;

use super::{UPLOAD_FRAME, Upload};
use crate::tests::{NAME, V4, World, acceptor, answered, configured_world, ok, pki, world};
use crate::{Io, Outcome, Refused, RunTime};

const SILENCE: Duration = Duration::from_secs(30);

/// What a store saw of one request: its head, lowercased, and its body, whole.
type Seen = (String, Vec<u8>);

/// A store at `at`, over TLS with `tls` or plain without: it reads each request's head and its `Content-Length` of
/// body, sends both on the channel, then answers `answer(path)`, or holds the connection open when that is empty.
fn serve_store(
    net: &SimNet,
    at: &str,
    tls: Option<TlsAcceptor>,
    answer: fn(&str) -> String,
) -> mpsc::UnboundedReceiver<Seen> {
    let server = net.host(&format!("store-{at}"), "store");
    let mut listener = server.listen(at).expect("a listener");
    let (seen, told) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let _server = server;
        while let Ok(stream) = listener.accept().await {
            let (tls, seen) = (tls.clone(), seen.clone());
            tokio::spawn(async move {
                let mut io: Box<dyn Io> = match tls {
                    Some(acceptor) => match acceptor.accept(stream).await {
                        Ok(tls) => Box::new(tls),
                        Err(_) => return,
                    },
                    None => Box::new(stream),
                };
                let Some((head, body)) = read_request(&mut io).await else { return };
                let path = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let _ = seen.send((head, body));
                let response = answer(&path);
                if response.is_empty() {
                    let mut sink = [0_u8; 1024];
                    while matches!(io.read(&mut sink).await, Ok(n) if n > 0) {}
                } else {
                    let _ = io.write_all(response.as_bytes()).await;
                    let _ = io.shutdown().await;
                }
            });
        }
    });
    told
}

/// One request read whole: its head, lowercased, and as many body bytes as its `Content-Length` says.
async fn read_request(io: &mut Box<dyn Io>) -> Option<Seen> {
    let mut read = Vec::new();
    let mut chunk = vec![0_u8; 64 * 1024];
    let end = loop {
        if let Some(at) = read.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        match io.read(&mut chunk).await {
            Ok(0) | Err(_) => return None,
            Ok(n) => read.extend_from_slice(&chunk[..n]),
        }
    };
    let head = String::from_utf8_lossy(&read[..end]).to_lowercase();
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .and_then(|l| l.trim().parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = read[end..].to_vec();
    while body.len() < length {
        match io.read(&mut chunk).await {
            Ok(0) | Err(_) => return None,
            Ok(n) => body.extend_from_slice(&chunk[..n]),
        }
    }
    Some((head, body))
}

/// A file of `len` bytes, each its index's low byte, so a frame out of order or short shows by value.
fn file_of(len: usize) -> (tempfile::NamedTempFile, Vec<u8>) {
    let bytes: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
    let file = tempfile::NamedTempFile::new().expect("a temp file");
    std::fs::write(file.path(), &bytes).expect("written");
    (file, bytes)
}

fn put(w: &World, url: &str, file: &tempfile::NamedTempFile) -> impl std::future::Future<Output = Outcome> + use<> {
    let client = w.client.clone();
    let upload = Upload::new(Method::PUT, url, file.path(), SILENCE);
    async move { client.upload(upload).await }
}

fn redirect_to(status: &str) -> String {
    format!("HTTP/1.1 {status}\r\nlocation: /b\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
}

/// A file of several frames reaches the store whole and in order, under its `Content-Length`, and the store's answer
/// is the upload's. SEEN RED with the body sent empty.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_reaches_the_store_whole_under_its_length() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let mut store = serve_store(&w.net, &format!("{NAME}:443"), Some(acceptor(&pki)), |_| ok("stored"));
    let (file, bytes) = file_of(3 * UPLOAD_FRAME + 17);
    let (status, body) = answered(put(&w, &format!("https://{NAME}/bucket/object"), &file).await);
    assert_eq!((status, &body[..]), (StatusCode::OK, &b"stored"[..]));
    let (head, sent) = store.recv().await.expect("a request");
    assert!(head.starts_with("put /bucket/object "), "{head}");
    assert!(head.contains(&format!("content-length: {}\r\n", bytes.len())), "{head}");
    assert!(sent == bytes, "the body arrived whole and in order ({} of {} bytes)", sent.len(), bytes.len());
}

/// A store that takes the body and never answers ends the upload at its silence, Unclear (the body was written, so
/// whether it landed is read back by value), never a hang. SEEN RED with the watchdog dropped (the row's own bound).
#[tokio::test(flavor = "multi_thread")]
async fn a_store_that_never_answers_ends_unclear_at_its_silence() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let mut store = serve_store(&w.net, &format!("{NAME}:443"), Some(acceptor(&pki)), |_| String::new());
    let (file, bytes) = file_of(UPLOAD_FRAME + 1);
    let uploading = tokio::spawn(put(&w, &format!("https://{NAME}/o"), &file));
    let (_, sent) = store.recv().await.expect("a request");
    assert_eq!(sent.len(), bytes.len());
    // The first silence sees the body taken; the next sees nothing more.
    for _ in 0..2 {
        w.clock.parked(1).await;
        w.clock.advance(SILENCE).await;
        w.clock.settle().await;
    }
    let outcome = uploading.await.expect("joined");
    assert!(matches!(&outcome, Outcome::Unclear { why } if why.contains("no progress")), "{outcome:?}");
}

/// A file that can't be read is refused by name before anything is dialled.
#[tokio::test(flavor = "multi_thread")]
async fn an_unreadable_file_is_refused_before_any_dial() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let gone = Upload::new(Method::PUT, &format!("https://{NAME}/o"), "/nonexistent/upload/body", SILENCE);
    let refused = w.client.upload(gone).await;
    assert!(matches!(&refused, Outcome::Refused(Refused::BodyUnreadable { why }) if why.contains("nonexistent")));
    let dir = tempfile::tempdir().expect("a dir");
    let a_dir = Upload::new(Method::PUT, &format!("https://{NAME}/o"), dir.path(), SILENCE);
    assert!(matches!(w.client.upload(a_dir).await, Outcome::Refused(Refused::BodyUnreadable { .. })));
    // A file this process may not read (E's must unreadable-is-dialled, m/87245): its metadata reads and its body never
    // does, so it is refused before the dial too.
    let (locked, _) = file_of(16);
    std::fs::set_permissions(locked.path(), std::os::unix::fs::PermissionsExt::from_mode(0o000)).expect("chmod");
    let no_read = Upload::new(Method::PUT, &format!("https://{NAME}/o"), locked.path(), SILENCE);
    let refused = w.client.upload(no_read).await;
    let denied = matches!(&refused, Outcome::Refused(Refused::BodyUnreadable { why }) if why.contains("ermission"));
    assert!(denied, "{refused:?}");
    assert!(w.dial.dialled().is_empty(), "nothing dialled: {:?}", w.dial.dialled());
}

/// A 307 sends the file again from its start to where it points, and a 303 turns the PUT into a GET with no body, as
/// every request's redirect does. SEEN RED with the file read once across hops (the second hop's body short).
#[tokio::test(flavor = "multi_thread")]
async fn a_307_sends_the_file_again_and_a_303_drops_it() {
    let pki = pki(&[NAME]);
    let (file, bytes) = file_of(2 * UPLOAD_FRAME + 5);
    for (status, again) in [("307 Temporary Redirect", true), ("303 See Other", false)] {
        let w = world(&[443], &pki);
        let answer: fn(&str) -> String = if again {
            |path| if path == "/a" { redirect_to("307 Temporary Redirect") } else { ok("stored") }
        } else {
            |path| if path == "/a" { redirect_to("303 See Other") } else { ok("stored") }
        };
        let mut store = serve_store(&w.net, &format!("{NAME}:443"), Some(acceptor(&pki)), answer);
        let (code, _) = answered(put(&w, &format!("https://{NAME}/a"), &file).await);
        assert_eq!(code, StatusCode::OK, "{status}");
        let (_, first) = store.recv().await.expect("the first hop");
        assert!(first == bytes, "{status}: the first hop's body whole");
        let (head, second) = store.recv().await.expect("the second hop");
        if again {
            assert!(head.starts_with("put /b "), "{head}");
            assert!(second == bytes, "{status}: sent again whole ({} of {})", second.len(), bytes.len());
        } else {
            assert!(head.starts_with("get /b ") && second.is_empty(), "{status}: {head}");
        }
    }
}

/// An upload to an operator's loopback entry (a MinIO on this host) goes plain to its address, its body whole.
#[tokio::test(flavor = "multi_thread")]
async fn an_upload_to_a_loopback_entry_goes_plain_to_its_address() {
    let pki = pki(&[NAME]);
    let (w, hosts) = configured_world(&pki);
    hosts.set(vec![RunTime::loopback(9000, "the instance's own MinIO")]).expect("configured");
    let mut store = serve_store(&w.net, &format!("{V4}:9000"), None, |_| ok("stored"));
    let (file, bytes) = file_of(UPLOAD_FRAME + 3);
    let url = format!("http://{}:9000/bucket/o", crate::EGRESS_LOOPBACK_HOST);
    let (status, _) = answered(put(&w, &url, &file).await);
    assert_eq!(status, StatusCode::OK);
    let (_, sent) = store.recv().await.expect("a request");
    assert!(sent == bytes);
    assert_eq!(w.dial.dialled(), vec![format!("{V4}:9000")]);
}

/// F's ask (m/87275), for an S3 `upload_part`: a range of the file goes as the body, its `Content-Length` its own
/// length, read from its offset; and a 307 sends the same range again, never the whole file or the range's start.
/// SEEN RED with the offset never sought (the file's start sent).
#[tokio::test(flavor = "multi_thread")]
async fn a_range_is_sent_from_its_offset_under_its_own_length_and_again_on_a_307() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let answer: fn(&str) -> String =
        |path| if path == "/a" { redirect_to("307 Temporary Redirect") } else { ok("stored") };
    let mut store = serve_store(&w.net, &format!("{NAME}:443"), Some(acceptor(&pki)), answer);
    let (file, bytes) = file_of(3 * UPLOAD_FRAME + 11);
    let (offset, len) = (UPLOAD_FRAME as u64 + 7, UPLOAD_FRAME as u64 + 3);
    let range = bytes[offset as usize..(offset + len) as usize].to_vec();
    let upload = Upload::new(Method::PUT, &format!("https://{NAME}/a"), file.path(), SILENCE).range(offset, len);
    let (status, _) = answered(w.client.upload(upload).await);
    assert_eq!(status, StatusCode::OK);
    for hop in ["put /a ", "put /b "] {
        let (head, sent) = store.recv().await.expect("a hop");
        assert!(head.starts_with(hop), "{head}");
        assert!(head.contains(&format!("content-length: {len}\r\n")), "{head}");
        assert!(sent == range, "{hop}: the range from its offset ({} bytes)", sent.len());
    }
}

/// A range that runs past the file's end is refused by name before any dial, never sent short under a longer length.
/// SEEN RED with the range unchecked.
#[tokio::test(flavor = "multi_thread")]
async fn a_range_past_the_files_end_is_refused_before_any_dial() {
    let pki = pki(&[NAME]);
    let w = world(&[443], &pki);
    let (file, _) = file_of(100);
    for (offset, len) in [(90, 11), (101, 0), (u64::MAX, 2)] {
        let past = Upload::new(Method::PUT, &format!("https://{NAME}/o"), file.path(), SILENCE).range(offset, len);
        let refused = w.client.upload(past).await;
        let named = matches!(&refused, Outcome::Refused(Refused::BodyUnreadable { why }) if why.contains("past the file's end"));
        assert!(named, "{offset}+{len}: {refused:?}");
    }
    let whole = Upload::new(Method::PUT, &format!("https://{NAME}/o"), file.path(), SILENCE).range(100, 0);
    assert!(!matches!(w.client.upload(whole).await, Outcome::Refused(_)), "an empty range at the end is the file's");
    assert_eq!(w.dial.dialled().len(), 1, "only the last was dialled: {:?}", w.dial.dialled());
}
