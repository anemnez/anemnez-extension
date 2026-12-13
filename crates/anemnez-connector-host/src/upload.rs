//! A request whose body is streamed from a file (F's ask, ergon:M/connector-host-file-request-body; D m/83287): an
//! object tier's PUT of many GB to S3, R2 or a MinIO on loopback, never held in memory whole.
//!
//! The body is read from its file in frames of [`UPLOAD_FRAME`], its length taken from the file before the request is
//! written and sent as its `Content-Length`. The exchange is bounded by `silence` alone, never by size or total time
//! (rule 4): each time `silence` passes with no frame taken by the connection and no answer, the request is over,
//! Unclear once a byte of it was written, else NotSent (rule 5). Admission, redirects and credentials are every
//! request's: a 307 or 308 opens the file again and sends it from its start, and a 301, 302 or 303 drops it.

use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use http::{HeaderMap, Method};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::{Body, Frame, SizeHint};
use tokio::io::{AsyncRead, ReadBuf};
use url::Url;

use crate::{Asked, Client, Failed, Outcome, Refused};

/// The bytes read from an upload's file per frame.
pub const UPLOAD_FRAME: usize = 64 * 1024;

/// The most an upload's answer is read of by default: a store's answer to a PUT is a few headers and a small body.
pub const UPLOAD_ANSWER_MAX: usize = 64 * 1024;

/// One request whose body is a file, read as the connection takes it. Built by [`Upload::new`]; its other fields are
/// set after, so a later field breaks no one.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Upload {
    pub method: Method,
    pub url: String,
    pub headers: HeaderMap,
    /// The file sent as the body, whole, its length read before the request is written.
    pub file: PathBuf,
    /// How long the exchange may make no progress (no frame taken, no answer): a stall is over between one and two of
    /// it, since progress is looked at once per `silence` (E's nit silence-says-longest).
    pub silence: Duration,
    /// The most answer bytes read; past it the answer is `AnsweredOverCap`.
    pub max_body: usize,
    /// Headers beyond `Authorization`, `Proxy-Authorization` and `Cookie` that carry a credential, kept with the
    /// request's own origin across a redirect, as [`crate::Request::credentials`].
    pub credentials: Vec<http::HeaderName>,
    /// One range of the file sent in place of the whole, as an S3 part is (F m/87275): `len` bytes from `offset`,
    /// its `Content-Length` `len`. `None` sends the file whole. Set by [`Upload::range`].
    pub range: Option<Range>,
}

/// A range of an upload's file: `len` bytes from `offset`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Range {
    /// Where the range starts in the file.
    pub offset: u64,
    /// How many bytes it holds, sent as the request's `Content-Length`.
    pub len: u64,
}

impl Upload {
    /// `method` to `url` with `file` as its body, bounded by `silence`: no headers, [`UPLOAD_ANSWER_MAX`], and no
    /// credential header beyond the three every request keeps.
    #[must_use]
    pub fn new(method: Method, url: &str, file: impl Into<PathBuf>, silence: Duration) -> Upload {
        Upload {
            method,
            url: url.to_owned(),
            headers: HeaderMap::new(),
            file: file.into(),
            silence,
            max_body: UPLOAD_ANSWER_MAX,
            credentials: Vec::new(),
            range: None,
        }
    }

    /// The same upload, sending only `len` bytes from `offset` (an S3 `upload_part`'s range, F m/87275). A range that
    /// runs past the file's end is refused before any dial; a 307 or 308 sends the same range again.
    #[must_use]
    pub fn range(mut self, offset: u64, len: u64) -> Upload {
        self.range = Some(Range { offset, len });
        self
    }
}

/// A body as a hop sends it: whole, or a file opened afresh for each hop, counting what the connection takes.
#[derive(Clone, Debug)]
pub(crate) enum Sent {
    Whole(Bytes),
    File { path: Arc<PathBuf>, offset: u64, length: u64, taken: Arc<AtomicU64> },
}

/// The body hyper is handed, of either kind.
pub(crate) type Sending = BoxBody<Bytes, std::io::Error>;

impl Sent {
    /// Its length, as `Content-Length` says it.
    pub(crate) fn length(&self) -> u64 {
        match self {
            Sent::Whole(bytes) => bytes.len() as u64,
            Sent::File { length, .. } => *length,
        }
    }

    /// The body for one hop: the bytes, or the file opened afresh at its range's offset.
    pub(crate) async fn open(&self) -> Result<Sending, String> {
        match self {
            Sent::Whole(bytes) => Ok(Full::new(bytes.clone()).map_err(|never| match never {}).boxed()),
            Sent::File { path, offset, length, taken } => {
                use tokio::io::AsyncSeekExt as _;
                let mut file = tokio::fs::File::open(path.as_path()).await.map_err(|e| unreadable(path, &e))?;
                if *offset > 0 {
                    file.seek(std::io::SeekFrom::Start(*offset)).await.map_err(|e| unreadable(path, &e))?;
                }
                Ok(FileBody { file, left: *length, taken: Arc::clone(taken), frame: vec![0; UPLOAD_FRAME] }.boxed())
            }
        }
    }
}

fn unreadable(path: &Path, e: &std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

/// A file read in frames as the connection asks for them, exactly `left` bytes more: one that ends sooner breaks the
/// body, never sends a short one under a longer `Content-Length`.
struct FileBody {
    file: tokio::fs::File,
    left: u64,
    taken: Arc<AtomicU64>,
    frame: Vec<u8>,
}

impl Body for FileBody {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, std::io::Error>>> {
        let this = self.get_mut();
        if this.left == 0 {
            return Poll::Ready(None);
        }
        let want = usize::try_from(this.left).map_or(UPLOAD_FRAME, |left| left.min(UPLOAD_FRAME));
        let mut read = ReadBuf::new(&mut this.frame[..want]);
        match Pin::new(&mut this.file).poll_read(cx, &mut read) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(e)) => Poll::Ready(Some(Err(e))),
            Poll::Ready(Ok(())) => {
                let filled = read.filled();
                if filled.is_empty() {
                    let short =
                        std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "the file ended before its length");
                    return Poll::Ready(Some(Err(short)));
                }
                let data = Bytes::copy_from_slice(filled);
                this.left -= data.len() as u64;
                this.taken.fetch_add(data.len() as u64, Ordering::SeqCst);
                Poll::Ready(Some(Ok(Frame::data(data))))
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        self.left == 0
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.left)
    }
}

impl Client {
    /// Send `upload`'s file as its request's body, admitted as every request is (a loopback entry's plain http
    /// included), its redirects followed on the list only, and its answer read whole up to `max_body`, all bounded by
    /// `upload.silence` of no progress on the injected clock.
    pub async fn upload(&self, upload: Upload) -> Outcome {
        let url = match Url::parse(&upload.url) {
            Ok(url) => url,
            Err(_) => return Outcome::Refused(Refused::Malformed { url: upload.url }),
        };
        if let Err(refused) = self.admit_request(&url) {
            return Outcome::Refused(refused);
        }
        let Upload { method, headers, file, silence, max_body, credentials, range, .. } = upload;
        let taken = Arc::new(AtomicU64::new(0));
        let written = Arc::new(AtomicBool::new(false));
        let whole = async {
            // Its length first, inside the bound (E's should the-files-own-wait-is-unbounded): a volume that doesn't
            // answer ends NotSent at the silence, never holds the upload. Each hop opens the file before its dial.
            let whole_length = match tokio::fs::metadata(&file).await {
                Ok(meta) if meta.is_file() => meta.len(),
                Ok(_) => {
                    let why = format!("{} isn't a file", file.display());
                    return Err(Failed::Refused(Refused::BodyUnreadable { why }));
                }
                Err(e) => return Err(Failed::Refused(Refused::BodyUnreadable { why: unreadable(&file, &e) })),
            };
            let (offset, length) = match range {
                None => (0, whole_length),
                Some(Range { offset, len }) if offset.checked_add(len).is_some_and(|end| end <= whole_length) => {
                    (offset, len)
                }
                Some(Range { offset, len }) => {
                    let why = format!(
                        "{}: the range of {len} bytes from {offset} runs past the file's end at {whole_length}",
                        file.display()
                    );
                    return Err(Failed::Refused(Refused::BodyUnreadable { why }));
                }
            };
            let body = Sent::File { path: Arc::new(file), offset, length, taken: Arc::clone(&taken) };
            let asked = Asked { method, headers, body, credentials };
            let opened = self.follow(url, asked, &written).await?;
            Ok::<_, Failed>(opened.read_whole(max_body).await)
        };
        let outcome = self.progressing(silence, &taken, &written, whole).await;
        outcome.unwrap_or_else(Into::into)
    }

    /// `work` while it progresses: each time `silence` passes on the clock with no more of the body `taken`, it is
    /// over, Unclear once a byte was `written`, else NotSent (rule 5). The answer's wait counts as one silence: a store
    /// answers a PUT as its last frame lands.
    async fn progressing<T>(
        &self,
        silence: Duration,
        taken: &AtomicU64,
        written: &AtomicBool,
        work: impl std::future::Future<Output = Result<T, Failed>>,
    ) -> Result<T, Failed> {
        let stalled = async {
            let mut seen = taken.load(Ordering::SeqCst);
            loop {
                self.clock.sleep(silence).await;
                let now = taken.load(Ordering::SeqCst);
                if now == seen {
                    return now;
                }
                seen = now;
            }
        };
        tokio::select! {
            biased;
            done = work => done,
            at = stalled => Err(if written.load(Ordering::SeqCst) {
                Failed::Unclear(format!("no progress within {silence:?}, {at} bytes of the body taken"))
            } else {
                // E's nit not-sent-says-no-connection (m/87316): a connection may stand with nothing of it written.
                Failed::NotSent(format!("nothing sent within {silence:?}"))
            }),
        }
    }
}

#[cfg(test)]
#[path = "upload_tests.rs"]
mod tests;
