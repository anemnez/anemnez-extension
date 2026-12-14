//! The cursor face's host (CONTRACT.md §2a; ergon:H/cursor-face, step b): `Cursor/Next` and `Cursor/Commit` served over
//! the product's log, its marks and its items, deciding through the pure [`crate::cursor_face`] kernel and adding no
//! mark logic of its own (rule 2).
//!
//! What the product plugs in (D m/58300, M m/58308):
//! - its **log**, as a hydramq-events [`Face`] (the one it serves Events from), which `Next` reads page by page and a
//!   rising `acked` commit reads over its range;
//! - its **marks**, a [`CursorMarks`] port: the face holds no lease and no Reach (rule 6), since a product's marks live
//!   in its own replicated state. The leader decides a commit with the kernel's own [`cursor_face::commit`], so no
//!   product forks mark logic;
//! - its **items**, a [`CursorItems`] function, pure (no I/O, no clock), deciding whose an event is and mapping it to the
//!   item in one call, so the face never parses a product's event;
//! - its **callers**: a product the plane proved ([`crate::plane::product_admits`]) on this face's list, near or carried,
//!   never a presenter's stamped call. Anyone else is `cursor-not-yours`. A recipient calling for itself waits on the
//!   SDK's judged Caller (D's step 2), built when one first does.
//!
//! A commit past an unreadable position is a deliberate loss, named on the wire and recorded by the leader before the
//! mark (D m/58507, m/58574; M m/58584): the host reads every rising `acked` commit's range with the product's items and
//! refuses a crossing no skip names. The read is bounded, reads at least one position per call so the mark always
//! rises in steps (D m/58608), and a read that can't finish or fails is Unclear, never admitted unread.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use anemnez_clock::Clock;
use anemnez_extension::refusal::{
    COMMIT_PAST_END, CURSOR_ITEM_UNREADABLE, CURSOR_MARK_UNSPECIFIED, CURSOR_MARKS_UNREAD, CURSOR_RANGE_UNREAD,
    CURSOR_SKIP_NOT_UNREADABLE, CURSOR_SKIP_UNNAMED, LOG_MOVED,
};
use hydramq_cursor::Marks;
use hydramq_events::{Event, EventsError, Face, Position, Read, Refused};

use crate::cursor_face::{self, Answer, Caller, Mark, Marked, Page, Pos, Scan, Step, position_of};
use crate::pb;

/// How long one `Cursor/Next` scans before it answers what it found, inside a delivery client's own bound (DELIVERY
/// §1b's `SOURCE_WITHIN`, 1.5 s).
pub const NEXT_WITHIN: Duration = Duration::from_millis(1_200);

/// How long a rising `acked` commit may read its range before it answers how far it read (`cursor-range-unread`).
pub const COMMIT_READ_WITHIN: Duration = Duration::from_millis(300);

/// How long the host waits on the port's commit before it answers Unclear (D m/59535, rule 4): a port that hangs
/// never hangs the call. With [`COMMIT_READ_WITHIN`], inside a delivery client's 1.5 s bound.
pub const COMMIT_WITHIN: Duration = Duration::from_millis(600);

/// How long the host waits on a port's marks read, for Next and Commit alike (D m/61735, rule 4): a port that reads
/// across the network (the SDK's default, over `Cursors::refresh`) and doesn't keep its own bound never hangs the call.
/// Past it the read is `cursor-marks-unread`, its blocking thread let finish and its answer dropped. A port bounds its
/// own read shorter, by [`PORT_MARGIN`] (D m/61827). Sized for a read-index round trip on the slowest link, not a local
/// read: MB14 on Wi-Fi waited about 220 ms to send alone (12-01 morning), so 500.
pub const MARKS_READ_WITHIN: Duration = Duration::from_millis(500);

/// How much shorter a port bounds its own marks read and commit than the host's bounds on them, so the port's own
/// bound fires first and its answer is the one said (rule 4, the inner shorter): `MARKS_READ_WITHIN - PORT_MARGIN`,
/// `COMMIT_WITHIN - PORT_MARGIN`.
pub const PORT_MARGIN: Duration = Duration::from_millis(100);

// A commit's three waits, one after another, inside a delivery client's own bound (DELIVERY §1b's `SOURCE_WITHIN`,
// 1.5 s), so the call answers before its caller gives up (rule 4, the inner shorter).
const _: () = assert!(
    MARKS_READ_WITHIN.as_millis() + COMMIT_READ_WITHIN.as_millis() + COMMIT_WITHIN.as_millis() <= 1_400,
    "a commit's waits sum inside the client's 1.5 s, less the client's margin (anemnez-extension-client's \
     COMMIT_WITHIN_AT_LEAST)"
);

/// How many events one page of a read takes.
const PAGE: usize = 256;

/// A position given up on purpose: the one a `cursor-item-unreadable` refusal named, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skip {
    /// The position given up.
    pub position: Pos,
    /// Why, for the record an audit reads.
    pub why: String,
    /// Who gave it up, as the face judged the caller (D m/58507: "by <caller>"): the product's code identifier, while a
    /// listed product is the only caller the face admits (D m/60067).
    pub by: String,
}

/// Why the product's marks couldn't take a commit. Non-exhaustive: a failure added later is a patch for every port.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CommitFailed {
    /// The leader's [`cursor_face::commit_judged`] refused a rise past what the host judged (`cursor-range-unread`).
    RangeUnread {
        /// How far the host judged the range.
        read_to: Pos,
    },
    /// `through` is past the log's end as the deciding writer holds it: `commit-past-end`, naming it.
    PastEnd {
        /// The log's last position.
        end: Pos,
    },
    /// The write was fenced: this replica's lease is no longer the live one.
    Fenced(String),
    /// This replica isn't the leader, and its own Reach to the leader gave up: Unclear, naming the leader to ask.
    NotLeader {
        /// The leader the next ask goes to, as the product knows it.
        leader: String,
    },
    /// No answer within the bound: it may or may not have landed. Asking again is safe, since a mark only rises.
    Unclear(String),
    /// Refused for certain, nothing written and nothing this build would write on asking again: its words start with
    /// the refusal's name (K m/61764: a skip the store can't record yet is no Unclear, which invites a retry for ever).
    Refused(String),
}

/// A commit's future.
pub type Committing<'a> = Pin<Box<dyn Future<Output = Result<Marked, CommitFailed>> + Send + 'a>>;

/// A product's marks: where the face reads a recipient's marks and moves them. The product's own, over its replicated
/// state, lease and Reach (D m/58300). The SDK's default one, over hydramq-cursors' `Cursors<S>` with the shared holder
/// and Reach, is the one a product takes unless its marks live elsewhere.
pub trait CursorMarks: Send + Sync + 'static {
    /// `recipient`'s marks as this replica holds them (they may lag a commit just made, which §2a allows). Always
    /// called on a blocking thread (`spawn_blocking`), for Next and Commit alike, so a port may block on its store's
    /// async read (`Handle::block_on`). The port bounds its own read, shorter than [`MARKS_READ_WITHIN`]: past that the
    /// host answers `cursor-marks-unread` and drops whatever the port answers later (M's nit, D m/61735).
    ///
    /// # Errors
    /// Why the store couldn't be read: never `Marks::default()`, which would read as a fresh recipient and hand every
    /// item again (`cursor-marks-unread`, M m/58308).
    fn marks(&self, recipient: &str) -> Result<Marks, String>;

    /// Move `recipient`'s `mark` through `through`, at the leader. The leader decides with
    /// [`cursor_face::commit_judged`] (its end, the marks, the change, and `judged_to`, how far the host read the range
    /// for unreadable positions: M m/59538), so a lagging replica never commits past what it read. When `skip` names a
    /// position, the leader writes the skip's fact on the product's log before the mark, keyed by (recipient,
    /// position), so a commit that dies between them leaves the record and an unmoved mark, and asking again writes it
    /// once.
    fn commit<'a>(
        &'a self,
        recipient: &'a str,
        mark: Mark,
        through: Pos,
        skip: Option<Skip>,
        judged_to: Pos,
    ) -> Committing<'a>;
}

/// A product's items: whose an event is, and the item it is for them. Pure: no I/O and no clock, so a page is one fold.
/// A lookup is the product's own projection, done before the event is written (D m/58300).
pub trait CursorItems: Send + Sync + 'static {
    /// The item `event` is for `recipient`, `None` when it isn't theirs. Its `position` is the host's to set.
    ///
    /// # Errors
    /// Why the event can't be read as an item (M m/58308): never `None`, which would move the scan past it silently.
    fn item(&self, event: &Event, recipient: &str) -> Result<Option<pb::CursorItem>, String>;
}

/// The cursor face, served. Cheap to clone: each read runs on a blocking thread with its own clone, as LogEvents reads.
#[derive(Clone)]
pub struct CursorFace {
    log: Arc<dyn Face>,
    marks: Arc<dyn CursorMarks>,
    items: Arc<dyn CursorItems>,
    products: Vec<String>,
    clock: Clock,
    /// The log's id, as its producer keeps it: said on every reply, and a commit naming another refused `log-moved`.
    /// Empty, the default, says nothing and checks nothing.
    log_id: String,
}

/// One page as the scan takes it: each event's item outcome, decided once.
type Outcome = Result<Option<pb::CursorItem>, String>;

impl CursorFace {
    /// The face over `log`, `marks` and `items`, admitting the product callers on `products` (their code identifiers:
    /// Agora's, Substrate's), near or carried.
    pub fn new(
        log: Arc<dyn Face>,
        marks: Arc<dyn CursorMarks>,
        items: Arc<dyn CursorItems>,
        products: Vec<String>,
        clock: Clock,
    ) -> CursorFace {
        CursorFace { log, marks, items, products, clock, log_id: String::new() }
    }

    /// The face saying `id` as its log's (D's must a-source-is-its-data, m/95927): the producer's id for this log, made
    /// once when the log was created and kept beside it, so a wiped or restored log has a new one. Every reply says it,
    /// and a commit naming another is refused `log-moved`.
    #[must_use]
    pub fn with_log(mut self, id: &str) -> CursorFace {
        id.clone_into(&mut self.log_id);
        self
    }

    /// The caller, as the plane proved it: a product on this face's list, judged by `product_admits` (its code identity,
    /// the house's team, its identifier listed), near or carried alike, else no one. A presenter's stamped call is
    /// whoever's it relays and never its own, so it is no one here (D's ruling on ergon:H/cursor-face-caller-port-shape,
    /// ending D m/60192's near-only interim). A recipient calling for itself is the ruling's step 2, built when one first
    /// does: a bound principal proves some principal, not that a claimed lane is theirs (D m/60067, "never lent").
    fn caller<T>(&self, request: &tonic::Request<T>) -> CallerOf {
        let judged = crate::accepted::judged(request);
        // A presenter's stamped call is whoever's it relays, never its own (M's m-stamp-presenter, D m/59578).
        let said = crate::plane::Said::of_metadata(request.metadata());
        match judged.map(|j| crate::plane::product_admits(j, said, Some(&self.products))) {
            Some(Ok(product)) => CallerOf::Product(product.identity.identifier),
            _ => CallerOf::Unknown,
        }
    }

    #[allow(clippy::result_large_err)] // A tonic Status is the handler's own error, returned as is.
    fn admit(&self, caller: &CallerOf, recipient: &str) -> Result<(), tonic::Status> {
        let products: Vec<&str> = self.products.iter().map(String::as_str).collect();
        let caller = match caller {
            CallerOf::Product(id) => Caller::Product(id),
            CallerOf::Unknown => Caller::Unknown,
        };
        cursor_face::admits(caller, recipient, &products)
            .map_err(|refused| tonic::Status::permission_denied(refused.to_string()))
    }

    /// One page from the log at `from`, each event's item decided once, or the read's own refusal as a page.
    fn page(&self, from: u64, max: usize, recipient: &str) -> Result<Page<(u64, Outcome)>, ReadFailed> {
        let at = Position { log: self.log.name().to_owned(), offset: from };
        match self.log.read(&at, max) {
            Ok(Read::Events { events, next }) => Ok(Page::Read {
                events: events
                    .into_iter()
                    .map(|(p, e)| (p.offset, (p.offset, self.items.item(&e, recipient))))
                    .collect(),
                next: next.offset,
            }),
            Ok(Read::Compacted { floor }) => Ok(Page::Compacted { floor: floor.offset }),
            // A read never answers Renew; a watch does. Read on from where it says.
            Ok(Read::Renew { next }) => Ok(Page::Read { events: Vec::new(), next: next.offset }),
            Err(EventsError::Refused(Refused::Trimmed { to, .. })) => Ok(Page::Trimmed { to: to.offset }),
            Err(other) => Err(ReadFailed(other.to_string())),
        }
    }

    /// `Cursor/Next`, decided on a blocking thread (its reads are the log's, sync): the recipient's items past `after`,
    /// or why not. The caller is judged here, from the request, before the thread.
    ///
    /// # Errors
    /// `cursor-not-yours`, `cursor-marks-unread`, `cursor-item-unreadable`, or a log that couldn't be read.
    #[allow(clippy::result_large_err)] // A tonic Status is the handler's own error, returned as is.
    pub async fn next_for<T>(
        &self,
        request: &tonic::Request<T>,
        asked: &pb::CursorNextRequest,
    ) -> Result<pb::CursorNextReply, tonic::Status> {
        let began = self.clock.now_mono();
        let caller = self.caller(request);
        self.admit(&caller, &asked.recipient)?;
        let marks = self.marks_of(&asked.recipient).await?;
        let (this, asked) = (self.clone(), asked.clone());
        tokio::task::spawn_blocking(move || this.next_decided(&asked, &marks, began))
            .await
            .map_err(|ended| tonic::Status::unavailable(format!("the read ended before it answered: {ended}")))?
    }

    /// `recipient`'s marks from the port, on a blocking thread, within [`MARKS_READ_WITHIN`] on the host's clock: a port
    /// that never answers is `cursor-marks-unread` at the bound, its thread let finish and its answer dropped.
    #[allow(clippy::result_large_err)] // A tonic Status is the handler's own error, returned as is.
    async fn marks_of(&self, recipient: &str) -> Result<Marks, tonic::Status> {
        let (port, who) = (Arc::clone(&self.marks), recipient.to_owned());
        let read = tokio::task::spawn_blocking(move || port.marks(&who));
        match self.clock.timeout(MARKS_READ_WITHIN, read).await {
            Ok(Ok(Ok(marks))) => Ok(marks),
            Ok(Ok(Err(why))) => Err(tonic::Status::unavailable(format!("{CURSOR_MARKS_UNREAD}: {why}"))),
            Ok(Err(ended)) => Err(tonic::Status::unavailable(format!(
                "{CURSOR_MARKS_UNREAD}: the marks' read ended before it answered: {ended}"
            ))),
            Err(_) => Err(tonic::Status::unavailable(format!(
                "{CURSOR_MARKS_UNREAD}: the marks weren't read within {MARKS_READ_WITHIN:?}; asking again is safe"
            ))),
        }
    }

    #[allow(clippy::result_large_err)] // A tonic Status is the handler's own error, returned as is.
    fn next_decided(
        &self,
        asked: &pb::CursorNextRequest,
        marks: &Marks,
        began: anemnez_clock::Mono,
    ) -> Result<pb::CursorNextReply, tonic::Status> {
        let marked = cursor_face::marked(marks);
        // From the call's start: the marks' read spends from the same bound.
        let deadline = began + NEXT_WITHIN;
        let max = usize::try_from(asked.max.max(1)).unwrap_or(1);
        let (mut scan, mut step) = Scan::new(asked.after, max, deadline, 0);
        let answer = loop {
            match step {
                Step::Answer(answer) => break answer,
                Step::Read { .. } if self.clock.now_mono() >= scan.deadline() => step = scan.bound(),
                Step::Read { from } => {
                    let page = self.page(from, scan.want().min(PAGE), &asked.recipient).map_err(ReadFailed::status)?;
                    step = scan.page_read(page, self.clock.now_mono(), |(_, outcome)| match outcome {
                        Ok(item) => Ok(item.is_some()),
                        Err(why) => Err(why.clone()),
                    });
                }
            }
        };
        let reply = |answer| pb::CursorNextReply {
            marks: Some(pb::CursorMarks { acked: marked.acked, handed: marked.handed }),
            read_at_ms: self.clock.now_wall().unix_millis(),
            answer: Some(answer),
            log: self.log_id.clone(),
        };
        match answer {
            Answer::Items { items, scanned_to } => {
                let items = items
                    .into_iter()
                    .filter_map(|(at, (_, outcome))| {
                        outcome.ok().flatten().map(|item| pb::CursorItem { position: at, ..item })
                    })
                    .collect();
                Ok(reply(pb::cursor_next_reply::Answer::Items(pb::CursorItems { items, scanned_to })))
            }
            Answer::Trimmed { from, to } => {
                Ok(reply(pb::cursor_next_reply::Answer::Trimmed(pb::CursorTrimmed { from, to })))
            }
            Answer::Unreadable { at, why } => Err(tonic::Status::failed_precondition(format!(
                "{CURSOR_ITEM_UNREADABLE}: the event at position {at} can't be read as an item ({why}); the way past it is \
                 a Commit {{ acked, through: {at} }} naming it as its skip"
            ))),
        }
    }

    /// Read `recipient`'s range (`acked`, `through`] and judge the crossings against `skip` (D m/58574, m/58608; M
    /// m/58584, m/58594). Answers the skip to record, if the range crosses it.
    #[allow(clippy::result_large_err)] // A tonic Status is the handler's own error, returned as is.
    fn crossings(
        &self,
        recipient: &str,
        acked: Pos,
        through: Pos,
        skip: Option<&Skip>,
    ) -> Result<(Option<Skip>, Pos), tonic::Status> {
        let deadline = self.clock.now_mono() + COMMIT_READ_WITHIN;
        let mut read_to = acked;
        let mut crossed: Option<Skip> = None;
        // Offset `read_to` holds position `read_to + 1`; read until position `through` is read.
        let mut from = acked;
        let mut first = true;
        while read_to < through {
            // The bound applies after the first page, so each call reads at least one position (D m/58608).
            if !first && self.clock.now_mono() >= deadline {
                return Err(tonic::Status::unavailable(format!(
                    "{CURSOR_RANGE_UNREAD}: read to {read_to} of {through} within {COMMIT_READ_WITHIN:?}; commit through \
                     {read_to} first, then on"
                )));
            }
            first = false;
            let want = usize::try_from(through - read_to).unwrap_or(PAGE).min(PAGE);
            let page = self.page(from, want, recipient).map_err(|ReadFailed(why)| {
                tonic::Status::unavailable(format!(
                    "{CURSOR_RANGE_UNREAD}: read to {read_to}; the log couldn't be read: {why}"
                ))
            })?;
            match page {
                // Below the retained start: a trim's own rule, never unreadable (D m/58574).
                Page::Trimmed { to } => {
                    read_to = read_to.max(to.min(through));
                    from = to;
                }
                Page::Compacted { floor } => {
                    read_to = read_to.max(position_of(floor).min(through));
                    from = floor + 1;
                }
                Page::Read { events, next } => {
                    if events.is_empty() && next <= from {
                        // The head: nothing past it to cross. A commit past the end is the leader's to refuse.
                        break;
                    }
                    for (offset, (_, outcome)) in events {
                        let at = position_of(offset);
                        if at > through {
                            break;
                        }
                        if let Err(why) = outcome {
                            match skip {
                                Some(named) if named.position == at && crossed.is_none() => {
                                    crossed = Some(named.clone())
                                }
                                // One skip names one position: a second is refused at it (M m/58584).
                                _ => {
                                    return Err(tonic::Status::failed_precondition(format!(
                                        "{CURSOR_SKIP_UNNAMED}: this commit crosses position {at}, which the product can't \
                                         read ({why}); name it as the commit's skip to give it up, on the record"
                                    )));
                                }
                            }
                        }
                        read_to = at;
                    }
                    read_to = read_to.max(next.min(through));
                    from = next;
                }
            }
        }
        match (skip, &crossed) {
            // A skip past what this host read was never judged here (a lagging log): never "reads fine" (rule 5), and
            // never refused here either (M m/59811). The leader decides with how far this host judged: Done for a
            // landed repeat, commit-past-end, or cursor-range-unread, since a skip past read_to means through past it.
            (Some(named), None) if named.position > read_to => Ok((None, read_to)),
            // A skip the range didn't cross because the read found it readable.
            (Some(named), None) if named.position > acked && named.position <= through => {
                Err(tonic::Status::failed_precondition(format!(
                    "{CURSOR_SKIP_NOT_UNREADABLE}: position {} reads fine, so it isn't given up; the record only ever \
                     names a real loss",
                    named.position
                )))
            }
            _ => Ok((crossed, read_to)),
        }
    }

    /// `Cursor/Commit`, decided: the marks as they now stand, or why not.
    ///
    /// # Errors
    /// `cursor-not-yours`, `cursor-mark-unspecified`, the skip's refusals, `cursor-range-unread`, `cursor-marks-unread`,
    /// `commit-past-end`, and the port's Fenced and Unclear.
    #[allow(clippy::result_large_err)] // A tonic Status is the handler's own error, returned as is.
    pub async fn commit_for<T>(
        &self,
        request: &tonic::Request<T>,
        asked: &pb::CursorCommitRequest,
    ) -> Result<pb::CursorCommitReply, tonic::Status> {
        let caller = self.caller(request);
        self.admit(&caller, &asked.recipient)?;
        // Marks read from another log are never moved against this one: unknown on either side is unchecked.
        if !asked.log.is_empty() && !self.log_id.is_empty() && asked.log != self.log_id {
            return Err(tonic::Status::failed_precondition(format!(
                "{LOG_MOVED}: this producer's log is now {}, not {}: it was wiped or restored since those marks were \
                 read, so nothing is moved; treat the source as new and read it from its beginning",
                self.log_id, asked.log
            )));
        }
        let mark = match pb::CursorMark::try_from(asked.mark) {
            Ok(pb::CursorMark::Acked) => Mark::Acked,
            Ok(pb::CursorMark::Handed) => Mark::Handed,
            _ => {
                return Err(tonic::Status::invalid_argument(format!(
                    "{CURSOR_MARK_UNSPECIFIED}: name the mark (acked or handed); none is never read as acked"
                )));
            }
        };
        let skip = asked.skip.as_ref().map(|s| Skip { position: s.position, why: s.why.clone(), by: caller.by() });
        if let Some(named) = &skip {
            if mark == Mark::Handed {
                return Err(tonic::Status::invalid_argument(format!(
                    "{CURSOR_SKIP_UNNAMED}: a skip rides only an acked commit; handed is advisory and gives up nothing"
                )));
            }
            if named.why.trim().is_empty() {
                return Err(tonic::Status::invalid_argument(format!(
                    "{CURSOR_SKIP_UNNAMED}: the skip of position {} says no why, and the record is the point",
                    named.position
                )));
            }
            if named.position > asked.through {
                return Err(tonic::Status::invalid_argument(format!(
                    "{CURSOR_SKIP_NOT_UNREADABLE}: the skip names position {}, past this commit's through {}",
                    named.position, asked.through
                )));
            }
        }
        let marks = self.marks_of(&asked.recipient).await?;
        let acked = cursor_face::marked(&marks).acked;
        // Only a rising acked commit can cross anything; at or below the mark it is the repeat of one that landed.
        let (skip, judged_to) = if mark == Mark::Acked && asked.through > acked {
            let (this, recipient, through) = (self.clone(), asked.recipient.clone(), asked.through);
            tokio::task::spawn_blocking(move || this.crossings(&recipient, acked, through, skip.as_ref()))
                .await
                .map_err(|ended| {
                    tonic::Status::unavailable(format!("the range read ended before it answered: {ended}"))
                })??
        } else {
            // Nothing given up: a handed commit, or one at or below the mark.
            (None, asked.through)
        };
        let committing = self.marks.commit(&asked.recipient, mark, asked.through, skip, judged_to);
        let marked = self
            .clock
            .timeout(COMMIT_WITHIN, committing)
            .await
            .map_err(|_| {
                tonic::Status::unavailable(format!(
                    "unclear: the commit had no answer within {COMMIT_WITHIN:?}; it may or may not have landed, and \
                     asking again is safe, since a mark only rises"
                ))
            })?
            .map_err(|failed| match failed {
                CommitFailed::PastEnd { end } => tonic::Status::failed_precondition(format!(
                    "{COMMIT_PAST_END}: the log ends at {end}; nothing past it is committed"
                )),
                CommitFailed::RangeUnread { read_to } => tonic::Status::unavailable(format!(
                    "{CURSOR_RANGE_UNREAD}: judged only through {read_to} here; commit through {read_to} first, then on"
                )),
                CommitFailed::Fenced(why) => tonic::Status::unavailable(format!("fenced: {why}; nothing was written")),
                CommitFailed::NotLeader { leader } => tonic::Status::unavailable(format!(
                    "unclear: the leader, {leader}, couldn't be reached; it may or may not have landed, and asking \
                     {leader} again is safe, since a mark only rises"
                )),
                CommitFailed::Unclear(why) => tonic::Status::unavailable(format!(
                    "unclear: {why}; it may or may not have landed, and asking again is safe, since a mark only rises"
                )),
                CommitFailed::Refused(why) => {
                    tonic::Status::failed_precondition(format!("{why}; nothing was written, and asking again won't"))
                }
            })?;
        Ok(pb::CursorCommitReply { marks: Some(pb::CursorMarks { acked: marked.acked, handed: marked.handed }) })
    }
}

/// The caller, owned, as the plane judged it.
enum CallerOf {
    Product(String),
    Unknown,
}

impl CallerOf {
    /// Who this caller is, for a skip's record.
    fn by(&self) -> String {
        match self {
            CallerOf::Product(id) => format!("product {id}"),
            CallerOf::Unknown => "no one judged".to_owned(),
        }
    }
}

/// The log couldn't be read, in its words.
struct ReadFailed(String);

impl ReadFailed {
    fn status(self) -> tonic::Status {
        tonic::Status::unavailable(format!("the log couldn't be read: {}; ask again", self.0))
    }
}

/// The cursor face as the API plane serves it: a product's [`CursorFace`], or, for a product that declares none, every
/// call refused `cursor-face-unserved` by name, as `events-call-unserved` is (CONTRACT.md §2a). So every product serves
/// the contract's Cursor service, readers first, and only one that mounts a face keeps marks.
#[derive(Clone, Default)]
pub enum CursorService {
    /// The product's face.
    Served(CursorFace),
    /// No face: refused by name.
    #[default]
    Unserved,
}

impl CursorService {
    fn unserved() -> tonic::Status {
        tonic::Status::unimplemented(format!(
            "{}: this product declares no cursor face; it keeps no recipient's marks to serve, so a retry won't either",
            anemnez_extension::refusal::CURSOR_FACE_UNSERVED
        ))
    }
}

#[tonic::async_trait]
impl pb::cursor_server::Cursor for CursorService {
    async fn next(
        &self,
        request: tonic::Request<pb::CursorNextRequest>,
    ) -> Result<tonic::Response<pb::CursorNextReply>, tonic::Status> {
        match self {
            CursorService::Served(face) => face.next(request).await,
            CursorService::Unserved => Err(CursorService::unserved()),
        }
    }

    async fn commit(
        &self,
        request: tonic::Request<pb::CursorCommitRequest>,
    ) -> Result<tonic::Response<pb::CursorCommitReply>, tonic::Status> {
        match self {
            CursorService::Served(face) => face.commit(request).await,
            CursorService::Unserved => Err(CursorService::unserved()),
        }
    }
}

#[tonic::async_trait]
impl pb::cursor_server::Cursor for CursorFace {
    async fn next(
        &self,
        request: tonic::Request<pb::CursorNextRequest>,
    ) -> Result<tonic::Response<pb::CursorNextReply>, tonic::Status> {
        let reply = self.next_for(&request, request.get_ref()).await?;
        Ok(tonic::Response::new(reply))
    }

    async fn commit(
        &self,
        request: tonic::Request<pb::CursorCommitRequest>,
    ) -> Result<tonic::Response<pb::CursorCommitReply>, tonic::Status> {
        let reply = self.commit_for(&request, request.get_ref()).await?;
        Ok(tonic::Response::new(reply))
    }
}

#[cfg(test)]
#[path = "cursor_host_tests.rs"]
mod tests;
