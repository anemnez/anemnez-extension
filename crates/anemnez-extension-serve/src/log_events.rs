//! The log face: a product's own hydramq-events log served through the contract's `Events/Call` and
//! `Events/Watch`, and the Journal's `Events/Events` as one bounded Call (CONTRACT.md `#a-products-events-are-read-through-one-call`,
//! `#a-products-events-are-pushed-through-one-watch`). It is the Journal's retiring step 2: the face exists here
//! once (rule 2), and each product moves onto it on its owner's queue.
//!
//! - **Authorized first.** A call's principal token is checked by the one [`Verifier`], then the product's own
//!   [`Authorize`] decides, inside [`AUTHORIZE_WITHIN`], before a byte of the log is read. There is no default:
//!   a product passes [`Authorize::allow_all`] by name if its log is everyone's.
//! - **Bounded, by one deadline.** A call's whole time on the face is one deadline started at admit
//!   ([`FACE_WITHIN`], a caller's minute less a hop), and the product's authorization and the log's read each take
//!   what remains of it, so the two never pass the caller's own bound and the stage that ran out is the one named.
//!   A call reads on the blocking pool, and a face holds at most [`CALLS_MAX`] reads at once (overridable); past
//!   it a call is refused `events-call-busy` at once. Each watch is a thread of its own, and a face holds at most
//!   [`WATCHES_MAX`] at once (overridable); past it a watch is refused `events-watch-busy` at once.
//! - **A slow consumer stalls only its own stream.** The thread pushes into a bounded channel; the log's writer
//!   never waits on it.
//! - **Every exit stops the watch.** The stream is the [`crate::watch`] kernel's, which stops the wire watch
//!   before any end: the drain (`draining`, after what was read), the token's expiry (`expired`), the consumer
//!   gone, or the producer's own end. A stream is authorized again each time it re-opens after its token's
//!   expiry, so a revoked grant stops a watch within one token's life.
//! - **An authorization can end sooner.** A product that admits a watch with [`Authorize::holding`] may say how
//!   long its answer holds ([`Admit::until`]) and keep a [`Revoke`] for it ([`Admit::revoked_by`]). Either ends
//!   the open stream `unauthorized` after what was already sent, stopping the wire watch first, so a grant that
//!   is revoked or reaches its end stops the reading at once, not at the token's next renewal.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anemnez_clock::{Clock, Mono};
use anemnez_extension::refusal;
use futures_util::Stream;
use hydramq_events::wire::{self, HOP_MARGIN, Stopper, WITHIN_MAX};
use hydramq_events::{Events, Face, Position, Read};
use tokio::sync::Notify;

use crate::accepted::Judged;
use crate::journal::{CALL_METHOD, EVENTS_METHOD, Ended, EventStream, StreamEnd, WATCH_METHOD};
use crate::pb;
use crate::principal::{Admitted, Verifier};
use crate::watch::{Driver, End, Input, Output};
use anemnez_extension::peer::Role;

/// The most watches one face holds at once, unless the product says otherwise ([`LogEvents::with_watches_max`]).
pub const WATCHES_MAX: usize = 16;
/// How long a call's read on the log may take at most: the wire's own longest read wait, plus a hop. A read gets
/// less when the call's [`FACE_WITHIN`] has less left.
pub const CALL_WITHIN: Duration = WITHIN_MAX.saturating_add(HOP_MARGIN);
/// The bound a caller holds on one call or watch-open: a minute.
pub const CALLER_WITHIN: Duration = Duration::from_secs(60);
/// One call's whole time on the face, from admit: the caller's minute less a hop, so the face always answers
/// before the caller's own bound passes and names its own stage (rule 4: an inner bound is shorter).
pub const FACE_WITHIN: Duration = CALLER_WITHIN.saturating_sub(HOP_MARGIN);
/// The most reads one face holds at once, unless the product says otherwise ([`LogEvents::with_calls_max`]): a
/// read past its bound keeps its blocking thread until the read ends, so they are counted (D m/20673).
pub const CALLS_MAX: usize = 16;
/// How long the product's [`Authorize`] may take, unless the product says otherwise: room for a person's card
/// (an Ask bound is 45 s). It is capped by what remains of the call's [`FACE_WITHIN`].
pub const AUTHORIZE_WITHIN: Duration = Duration::from_secs(50);
/// The frames a watch thread may read ahead of its consumer.
pub const WATCH_BUFFER: usize = 4;

/// The wait a busy refusal asks for before the same call (D m/49764): a read's or a watch's place frees as one ends,
/// so a second is a fair first wait, and a follower's kernel backs off from it.
pub const BUSY_AFTER: Duration = Duration::from_secs(1);

/// A busy refusal (`events-call-busy`, `events-watch-busy`), as gRPC answers it: RESOURCE_EXHAUSTED, the house-form
/// message `said`, and its teaching, the same call after [`BUSY_AFTER`] (`Failed(Later)`). A client reads that as busy
/// by value, never off the code or the words (D m/49764).
fn busy(code: &str, said: String) -> tonic::Status {
    use anemnez_extension::teaching::{Recovery, Teaching, Whose, status_details};
    let after_ms = u64::try_from(BUSY_AFTER.as_millis()).unwrap_or(u64::MAX);
    let expected = format!("the same call again, after {BUSY_AFTER:?}");
    let teaching = Teaching::failed(code, expected, Recovery::Later { after_ms }, Whose::Caller);
    let details = status_details(tonic::Code::ResourceExhausted as i32, &said, &teaching);
    tonic::Status::with_details(tonic::Code::ResourceExhausted, said, bytes::Bytes::from(details))
}

/// Which of the log face's methods is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// `Events/Call`: one read of the log.
    Call,
    /// `Events/Watch`: the log, pushed.
    Watch,
}

/// What the product's [`Authorize`] is asked about: the method, the peer the accept judged, and the verified
/// principal (`None` when the rollout rule admitted a call that carried no token).
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Asked {
    /// The method.
    pub method: Method,
    /// The connection's judged peer, when it came in on an accepted connection.
    pub judged: Option<Judged>,
    /// The verified principal token's claims.
    pub admitted: Option<Admitted>,
    /// A house reader, when the call carried no token and came from one (D m/39080, m/40623): a distinct principal,
    /// its code identity, never "anyone" and never a lane. A product whose facts are fit for any house reader admits
    /// it; one that keeps a private subject refuses it by name. `None` for every other call.
    pub house: Option<House>,
    /// The request's metadata, as the call carried it: what a product attributes the call to beside its principal
    /// (Agora's stamp naming the lane, `mcp::Stamp`). It attributes, never authorizes: a decision reads `judged` and
    /// `admitted`.
    pub metadata: tonic::metadata::MetadataMap,
    /// The log the request asks of (ergon:M/asked-names-its-log, I m/84324), read from the request before it is asked,
    /// so a face serving several logs is authorized per log: `Events/Events` from its cursor's `<log>:`, `Events/Call`
    /// and `Events/Watch` from hydramq-events' own `wire::request_log`. On a one-log face, a request that names none
    /// asks of that log, said by name. `None` for a request that names no log on a many-log face (a latest over the
    /// producer's own) and for bytes that aren't a request, which the read then refuses as it always has. It is what was
    /// asked, not what is served: a log the face doesn't serve is refused after the decision, by the read, as before,
    /// so a caller nobody admitted never learns the logs' names.
    pub log: Option<String>,
}

/// A house principal (D m/39080, m/40623): a caller signed by the house's team, read by its code identity with no
/// principal token. Either a local peer the SDK's API policy admitted as [`Role::HouseReader`] (the product's own
/// policy refused it), or a carried caller whose preface proves the house's team ([`crate::plane::house_signed`]), or
/// a local caller the product names ([`LogEvents::with_local_house_readers`]). Its team is always the house's.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct House {
    /// The signing identifier, `ai.anemnez.themisd`.
    pub identifier: String,
    /// The node aegisd said a carried house caller came from; `None` for a local one.
    pub via: Option<String>,
    /// What proved it the house's.
    pub by: HouseBy,
}

/// What proved a [`House`] principal the house's, each without a principal token. More may come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HouseBy {
    /// The accept judged it [`Role::HouseReader`]: house-signed, and the product's own policy refused it.
    Reader,
    /// Its preface, carried by aegisd from another host.
    Preface,
    /// A local caller the product's policy admitted as [`Role::Other`], house-signed and named by the product
    /// ([`LogEvents::with_local_house_readers`]).
    Identity,
}

impl HouseBy {
    /// How its reads say it, under [`HOUSE_READS_TARGET`].
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            HouseBy::Reader => "house-reader",
            HouseBy::Preface => "carried-preface",
            HouseBy::Identity => "house-reader-by-identity",
        }
    }
}

/// The target a house reader's admitted reads are said under, naming the identifier (D m/40623 (4): who reads facts
/// stays visible): its first read, then each minute's count ([`crate::house_reads`], E m/41723).
pub const HOUSE_READS_TARGET: &str = "anemnez_extension_serve::house_reads";

/// The house principal of a call that carried no token, from the connection its accept judged: a house reader by its
/// code identity, or a carried caller whose preface proves the house's team. `None` for any other. Pure.
#[must_use]
pub fn house_of(judged: Option<&Judged>) -> Option<House> {
    let judged = judged?;
    match judged.role {
        Role::HouseReader => local_house(judged, HouseBy::Reader),
        Role::Carried => crate::plane::house_signed(judged).ok().map(|caller| House {
            identifier: caller.identity.identifier,
            via: Some(caller.node),
            by: HouseBy::Preface,
        }),
        _ => None,
    }
}

/// A local peer whose code identity, as the accept verified it, is the house team's. Pure.
fn local_house(judged: &Judged, by: HouseBy) -> Option<House> {
    let code = judged.peer.code.as_ref().ok().filter(|code| code.team == anemnez_trust::ANEMNEZ_TEAM)?;
    Some(House { identifier: code.identifier.clone(), via: None, by })
}

/// The house principal of a local caller the product's policy admitted as [`Role::Other`], when its code identity is
/// the house team's and the product named its identifier in `readers`. Apart from [`house_of`], which a product asks
/// of any call and never names such a caller. Pure.
fn named_house(judged: Option<&Judged>, readers: &[String]) -> Option<House> {
    let judged = judged.filter(|j| j.role == Role::Other)?;
    local_house(judged, HouseBy::Identity).filter(|house| readers.contains(&house.identifier))
}

/// The product's hold on an authorization it gave a watch: [`Revoke::revoke`] ends every stream admitted under it,
/// `unauthorized`, after what was already sent. Clones share one hold. A call is one read, so it ignores it.
#[derive(Clone, Debug, Default)]
pub struct Revoke(Arc<RevokeInner>);

#[derive(Debug, Default)]
struct RevokeInner {
    revoked: std::sync::atomic::AtomicBool,
    said: Notify,
}

impl Revoke {
    /// A hold not yet revoked.
    #[must_use]
    pub fn new() -> Revoke {
        Revoke::default()
    }

    /// Revoke it: every stream admitted under it ends. Revoking twice is revoking once.
    pub fn revoke(&self) {
        self.0.revoked.store(true, Ordering::SeqCst);
        self.0.said.notify_waiters();
    }

    /// Whether it is revoked.
    #[must_use]
    pub fn is_revoked(&self) -> bool {
        self.0.revoked.load(Ordering::SeqCst)
    }

    /// Resolves once it is revoked (at once if it already is).
    async fn revoked(&self) {
        loop {
            let said = self.0.said.notified();
            tokio::pin!(said);
            said.as_mut().enable();
            if self.is_revoked() {
                return;
            }
            said.await;
        }
    }
}

/// What a product's [`Authorize::holding`] answers when it admits: how long the answer holds for a watch. The
/// default holds for the stream's token's life.
#[derive(Clone, Debug, Default)]
pub struct Admit {
    until: Option<Mono>,
    revoke: Option<Revoke>,
}

impl Admit {
    /// Admitted, holding for the token's life.
    #[must_use]
    pub fn admitted() -> Admit {
        Admit::default()
    }

    /// Holding until `until` on the face's clock (a grant's end, as the product reads it): past it, an open watch
    /// ends `unauthorized`. The token's own expiry still ends it sooner, `expired`.
    #[must_use]
    pub fn until(mut self, until: Mono) -> Admit {
        self.until = Some(until);
        self
    }

    /// Holding until `revoke` is revoked: then an open watch ends `unauthorized`.
    #[must_use]
    pub fn revoked_by(mut self, revoke: Revoke) -> Admit {
        self.revoke = Some(revoke);
        self
    }
}

type Decision = Pin<Box<dyn Future<Output = Result<Admit, String>> + Send + 'static>>;

/// The product's own decision on each `Events/Call` and `Events/Watch`. A refusal's reason is served after
/// `unauthorized`. There is no default: [`Authorize::allow_all`] is a value a product passes by name.
#[derive(Clone)]
pub struct Authorize(Arc<dyn Fn(Asked) -> Decision + Send + Sync>);

impl Authorize {
    /// The product's decision, holding for the token's life once given.
    pub fn new<F, Fut>(decide: F) -> Authorize
    where
        F: Fn(Asked) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), String>> + Send + 'static,
    {
        Authorize::holding(move |asked| {
            let decided = decide(asked);
            async move { decided.await.map(|()| Admit::admitted()) }
        })
    }

    /// The product's decision, saying how long it holds for a watch: [`Admit::until`] a grant's end, and
    /// [`Admit::revoked_by`] a [`Revoke`] the product keeps. Either ends an open watch `unauthorized`.
    pub fn holding<F, Fut>(decide: F) -> Authorize
    where
        F: Fn(Asked) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Admit, String>> + Send + 'static,
    {
        Authorize(Arc::new(move |asked| Box::pin(decide(asked))))
    }

    /// Every verified caller may read the log: for a log that is everyone's, said by name.
    #[must_use]
    pub fn allow_all() -> Authorize {
        Authorize::new(|_| async { Ok(()) })
    }

    /// Every caller the API plane admitted on this host reads the log, and a far caller (through aegisd) only as a
    /// house product, its preface proving the house's team ([`house_of`]): the rule for a log whose readers are this
    /// host's products and the house's, on a plane opened to other hosts (horaid's first, ergon:L/horaid-events-house-only,
    /// D m/42661; Herald's next, O m/47881). Decided by [`local_or_far_house`].
    #[must_use]
    pub fn local_or_far_house() -> Authorize {
        Authorize::new(|asked| {
            let decided = local_or_far_house(asked.judged.as_ref().map(|j| j.role), asked.house.is_some());
            async move { decided.map_err(str::to_owned) }
        })
    }
}

/// Why [`Authorize::local_or_far_house`] refuses a far caller with no house preface.
pub const FAR_NOT_HOUSE: &str = "this log is read from another host by house products only, and this caller came \
     through aegisd without a preface proving the house's team: run the reader as a team-signed house build, or ask \
     the product's owner for a grant";

/// Why [`Authorize::local_or_far_house`] refuses a call that no accept judged.
pub const UNJUDGED_READER: &str =
    "this log is read only on a connection its API plane judged at accept, and this call had none";

/// Why [`Authorize::local_or_far_house`] refuses a role it doesn't name: one the SDK added after this build (D m/42971).
pub const ROLE_UNDECIDED: &str = "this log admits only the caller roles it names, and this caller's role is one it \
     hasn't decided: ask the SDK's steward to decide it in local_or_far_house";

/// [`Authorize::local_or_far_house`]'s decision, from the connection's judged role and whether a house principal was
/// found in it. A proven house principal reads whatever its role, since its preface is the stronger proof (M m/48140).
/// Without one, every local role is named, so a role added later ([`Role`] is non-exhaustive) is refused,
/// [`ROLE_UNDECIDED`], until it is decided here. Pure, so each arm is a row.
///
/// # Errors
/// [`UNJUDGED_READER`], [`FAR_NOT_HOUSE`] or [`ROLE_UNDECIDED`], by name.
pub fn local_or_far_house(role: Option<Role>, house: bool) -> Result<(), &'static str> {
    match (role, house) {
        (None, _) => Err(UNJUDGED_READER),
        (Some(_), true) => Ok(()),
        (Some(Role::Carried), false) => Err(FAR_NOT_HOUSE),
        (Some(Role::Fabricd | Role::Agora | Role::Other | Role::HouseReader), false) => Ok(()),
        (Some(_), false) => Err(ROLE_UNDECIDED),
    }
}

impl std::fmt::Debug for Authorize {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Authorize")
    }
}

/// Where [`LogEvents`] reads a product's log (L m/30712): held open for the server's whole life (`Arc<Events>`, every
/// product's today), or opened for each read under its writer's lock, as horaid opens Horai's logs, whose writer is
/// Horai's CLI and whose library is one process per log (horai HORAID.md §4).
pub trait Log: Send + Sync + 'static {
    /// The log's name, as positions in it carry it.
    fn name(&self) -> &str;

    /// Run `read` once with the log open, opening it within `within` when it isn't held.
    ///
    /// # Errors
    /// [`Busy`] when the log couldn't be opened within `within`: its writer holds it.
    fn with(&self, within: Duration, read: &mut dyn FnMut(&Events)) -> Result<(), Busy>;

    /// As [`Log::with`], saying which way the log couldn't be read: [`Unopened::Busy`], its writer holds it (retry), or
    /// [`Unopened::Unreadable`], it won't open or read at all (a retry won't either: D m/32403). The face reads through
    /// this; a log that can be unreadable says so here. Its default is [`Log::with`], every failure busy, so a [`Log`]
    /// written before it is unchanged (readers first).
    ///
    /// # Errors
    /// [`Unopened`], by its kind.
    fn open_with(&self, within: Duration, read: &mut dyn FnMut(&Events)) -> Result<(), Unopened> {
        self.with(within, read).map_err(Unopened::from)
    }

    /// The log, when it is held open: a Call reads it and a Watch streams from it as they always have. A log opened
    /// for each read has none, and is served through [`crate::reread::ReRead`] instead.
    fn held(&self) -> Option<Arc<Events>> {
        None
    }

    /// The log as a face of its own, when it is served as one (O, ERGON-HA step 5): a held log, or a face over a store
    /// that is no hydramq-events `Events`, as a replicated partition's `PartitionEvents` is. A Call reads it and a Watch
    /// streams from it as a held log; None is read through [`crate::reread::ReRead`]. Its default is [`Log::held`], so
    /// a [`Log`] written before it is unchanged (readers first).
    fn face(&self) -> Option<Arc<dyn Face>> {
        self.held().map(|events| events as Arc<dyn Face>)
    }

    /// What tells a wait the log changed, for a log opened per read: its owner bumps it on every write it learns of
    /// (horaid, from its kqueue on the stream's file, following the file through a replace: D m/31023). None waits on
    /// the bound alone (L m/31024).
    fn changes(&self) -> Option<Arc<crate::reread::Changes>> {
        None
    }
}

/// A face served as one log of a [`LogEvents`] (O, ERGON-HA step 5): a store that is no hydramq-events `Events`, such as
/// a replicated partition's `PartitionEvents` (hydramq-replication's `serve_events_judged`), beside a product's own
/// logs on one face by [`LogEvents::over_many`]. It is read only as its face, so it is never opened per read.
pub struct FaceLog(Arc<dyn Face>);

impl FaceLog {
    /// `face`, served under its own name.
    #[must_use]
    pub fn new(face: Arc<dyn Face>) -> FaceLog {
        FaceLog(face)
    }
}

impl Log for FaceLog {
    fn name(&self) -> &str {
        self.0.name()
    }

    fn with(&self, _within: Duration, _read: &mut dyn FnMut(&Events)) -> Result<(), Busy> {
        Err(Busy(format!("{} is served as a face, never opened per read", self.0.name())))
    }

    fn open_with(&self, _within: Duration, _read: &mut dyn FnMut(&Events)) -> Result<(), Unopened> {
        Err(Unopened::Unreadable(format!("{} is served as a face, never opened per read", self.0.name())))
    }

    fn face(&self) -> Option<Arc<dyn Face>> {
        Some(Arc::clone(&self.0))
    }
}

/// A log that couldn't be opened within its bound, and why, as its [`Log`] says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Busy(pub String);

/// Why a [`Log`] couldn't be read, by kind (D m/32403): the face answers each by its own name, so a broken log is never
/// taken for load. Non-exhaustive, so a third kind is a patch for every caller that matches it (M m/33274).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unopened {
    /// Its writer held it past the bound: `events-call-busy`, retry.
    Busy(String),
    /// It won't open or read (a damaged log, a directory that can't be made): `events-log-unreadable`, never retried.
    Unreadable(String),
}

impl From<Busy> for Unopened {
    fn from(Busy(why): Busy) -> Unopened {
        Unopened::Busy(why)
    }
}

/// A log held open for the server's life: every read is at once, and its Watch streams from it.
impl Log for Arc<Events> {
    fn name(&self) -> &str {
        Events::name(self)
    }

    fn with(&self, _within: Duration, read: &mut dyn FnMut(&Events)) -> Result<(), Busy> {
        read(self);
        Ok(())
    }

    fn held(&self) -> Option<Arc<Events>> {
        Some(Arc::clone(self))
    }
}

/// A product's own log, served through the contract's `Events` face.
pub struct LogEvents {
    log: crate::many::Logs,
    verifier: Verifier,
    authorize: Authorize,
    clock: Clock,
    watches_max: usize,
    calls_max: usize,
    authorize_within: Duration,
    open: Arc<AtomicUsize>,
    reading: Arc<AtomicUsize>,
    closed: Arc<Notify>,
    /// The local house readers this log's product names ([`LogEvents::with_local_house_readers`]); none unless said.
    local_house_readers: Vec<String>,
    /// Each house reader's reads, said at a bounded rate ([`crate::house_reads`]).
    house_reads: Arc<std::sync::Mutex<crate::house_reads::Tally>>,
    /// The node a replica's reads are said from ([`LogEvents::read_at`]).
    node: Option<String>,
    /// Why this face may serve nothing: its descriptor's scope can't hold a replica's cursors
    /// ([`crate::replica::REPLICA_NEEDS_SWARM_SCOPE`]), set when [`crate::ApiFaces`] are built.
    misdeclared: Option<String>,
}

impl LogEvents {
    /// `log` served to callers `verifier` admits and `authorize` allows. `clock` should be the verifier's, so a
    /// stream's expiry is a deadline on it.
    pub fn new(log: Arc<Events>, verifier: Verifier, authorize: Authorize, clock: Clock) -> LogEvents {
        LogEvents::over(Arc::new(log), verifier, authorize, clock)
    }

    /// As [`LogEvents::new`], reading the log through `log` (L m/30712): each Call opens it once, within what the
    /// call has left, and one that can't be opened in time is `events-call-busy` by name.
    pub fn over(log: Arc<dyn Log>, verifier: Verifier, authorize: Authorize, clock: Clock) -> LogEvents {
        LogEvents::over_logs(crate::many::Logs::One(log), verifier, authorize, clock)
    }

    /// As [`LogEvents::over`], one face over several named logs (L m/32091, D m/32100): a Call or Watch reads the log
    /// its request's position names, never another, and one it doesn't serve is refused by name, naming those it does.
    /// Each log keeps its own changes and Busy, so one log's writer never holds another's reads. Latest is refused by
    /// name until a request can name its log ([`crate::many::LATEST_NEEDS_ITS_LOG`]).
    ///
    /// # Errors
    /// `log-names-twice` for two logs of one name, `log-unnamed` for an empty name or none at all, and
    /// `log-misnamed` for a name that isn't its log's own ([`Log::name`]; M's nit, O m/40956): a request's position
    /// names a log by what the log calls itself, so a face keyed by any other name would serve it under two.
    pub fn over_many(
        logs: Vec<(String, Arc<dyn Log>)>,
        verifier: Verifier,
        authorize: Authorize,
        clock: Clock,
    ) -> Result<LogEvents, String> {
        if logs.is_empty() || logs.iter().any(|(name, _)| name.is_empty()) {
            return Err("log-unnamed: a many-log face serves one or more logs, each by a name".into());
        }
        if let Some((name, log)) = logs.iter().find(|(name, log)| name != log.name()) {
            return Err(format!("log-misnamed: {name:?} names a log that calls itself {:?}", log.name()));
        }
        let mut seen = std::collections::BTreeSet::new();
        if let Some((name, _)) = logs.iter().find(|(name, _)| !seen.insert(name.clone())) {
            return Err(format!("log-names-twice: {name:?} names two logs on one face"));
        }
        LogEvents::over_families(logs, Vec::new(), verifier, authorize, clock)
    }

    /// [`LogEvents::over_many`], beside `families` whose logs the product opens while it serves (a book per owner,
    /// `book/<owner>`; ergon:M/history-log-family): a request naming a log no fixed one is called is read from the
    /// family of the longest prefix it starts with, asked then, so a log opened after the face started is served.
    /// A fixed name always wins over a family's.
    ///
    /// # Errors
    /// As [`LogEvents::over_many`], and `family-unnamed` for an empty prefix, `family-twice` for two of one prefix.
    pub fn over_families(
        logs: Vec<(String, Arc<dyn Log>)>,
        families: Vec<Arc<dyn crate::many::Family>>,
        verifier: Verifier,
        authorize: Authorize,
        clock: Clock,
    ) -> Result<LogEvents, String> {
        if families.iter().any(|f| f.prefix().is_empty()) {
            return Err("family-unnamed: a family of logs serves one prefix, never an empty one".into());
        }
        let mut prefixes = std::collections::BTreeSet::new();
        if let Some(f) = families.iter().find(|f| !prefixes.insert(f.prefix().to_owned())) {
            return Err(format!("family-twice: {:?} names two families on one face", f.prefix()));
        }
        Ok(LogEvents::over_logs(crate::many::Logs::Many { named: logs, families }, verifier, authorize, clock))
    }

    fn over_logs(log: crate::many::Logs, verifier: Verifier, authorize: Authorize, clock: Clock) -> LogEvents {
        LogEvents {
            log,
            verifier,
            authorize,
            clock,
            watches_max: WATCHES_MAX,
            calls_max: CALLS_MAX,
            authorize_within: AUTHORIZE_WITHIN,
            open: Arc::new(AtomicUsize::new(0)),
            reading: Arc::new(AtomicUsize::new(0)),
            closed: Arc::new(Notify::new()),
            local_house_readers: Vec::new(),
            house_reads: Arc::default(),
            node: None,
            misdeclared: None,
        }
    }

    /// Say each read of a replica's log from `node` (ergon:M/log-face-any-replica, D m/42395): Call, Watch and
    /// `Events/Events` answer [`anemnez_extension::READ_AT_METADATA`] = `<node>@<end>`, the end being what this
    /// replica had committed of the log the read named ([`Face::end`]), and a `replica-behind` refusal names it too.
    /// A log whose face says no end (a product's own, not replicated) is said by no header.
    #[must_use]
    pub fn read_at(mut self, node: impl Into<String>) -> LogEvents {
        self.node = Some(node.into());
        self
    }

    /// The logs this face reads from a replica, so its descriptor must declare SWARM.
    pub(crate) fn replicas(&self) -> Vec<String> {
        self.log.replicas()
    }

    /// Serve nothing, each call refused `why` by name: its faces were built with a scope it can't hold.
    pub(crate) fn misdeclared(&mut self, why: String) {
        self.misdeclared = Some(why);
    }

    #[allow(clippy::result_large_err)] // A tonic Status is the handler's own error, returned as is.
    fn declared(&self) -> Result<(), tonic::Status> {
        self.misdeclared.as_ref().map_or(Ok(()), |why| Err(tonic::Status::failed_precondition(why.clone())))
    }

    /// Where this face's reads are said from.
    fn said(&self) -> crate::replica::ReadAt {
        crate::replica::ReadAt { node: self.node.clone() }
    }

    /// Let each local caller signed by the house's team under one of `identifiers` read this log with no principal
    /// token, as a [`House`] known by [`HouseBy::Identity`]: for a product whose policy must admit every local peer as
    /// [`Role::Other`] (irisd, whose cards every product raises), so no peer of it is ever a [`Role::HouseReader`].
    /// [`Authorize`] still decides. A call that carries a token is judged by it, never by its signature. Each reader
    /// is named because the house's command lines carry the same team, and any agent on the host can run one.
    #[must_use]
    pub fn with_local_house_readers<I: Into<String>>(mut self, identifiers: impl IntoIterator<Item = I>) -> LogEvents {
        self.local_house_readers = identifiers.into_iter().map(Into::into).collect();
        self
    }

    /// At most `max` watches at once, instead of [`WATCHES_MAX`].
    #[must_use]
    pub fn with_watches_max(mut self, max: usize) -> LogEvents {
        self.watches_max = max;
        self
    }

    /// At most `max` reads at once, instead of [`CALLS_MAX`].
    #[must_use]
    pub fn with_calls_max(mut self, max: usize) -> LogEvents {
        self.calls_max = max;
        self
    }

    /// The reads holding a blocking thread now.
    #[must_use]
    pub fn calls_open(&self) -> usize {
        self.reading.load(Ordering::SeqCst)
    }

    /// The product's [`Authorize`] answers within `within`, instead of [`AUTHORIZE_WITHIN`].
    #[must_use]
    pub fn with_authorize_within(mut self, within: Duration) -> LogEvents {
        self.authorize_within = within;
        self
    }

    /// The watch threads running now.
    #[must_use]
    pub fn watches_open(&self) -> usize {
        self.open.load(Ordering::SeqCst)
    }

    /// Wakes whenever a watch thread ends (for a host, or a row, waiting on [`LogEvents::watches_open`]).
    #[must_use]
    pub fn watch_ended(&self) -> Arc<Notify> {
        Arc::clone(&self.closed)
    }

    /// What remains of a call's one deadline.
    fn left(&self, deadline: Mono) -> Duration {
        deadline.saturating_since(self.clock.now_mono())
    }

    /// The token checked, then the product's decision, within what remains of `deadline` (and at most
    /// [`AUTHORIZE_WITHIN`]): the verified principal, or the refusal by name.
    #[allow(clippy::result_large_err)] // A tonic Status is the handler's own error, returned as is.
    async fn admit<M>(
        &self,
        path: &str,
        method: Method,
        request: &tonic::Request<M>,
        log: Option<String>,
        deadline: Mono,
    ) -> Result<(Option<Admitted>, Admit), tonic::Status> {
        let judged = crate::accepted::judged(request);
        // A house caller with no token is its code identity, never the rollout's absent caller (D m/40623).
        let house = matches!(crate::principal::carried(request), crate::principal::Carried::Absent)
            .then(|| house_of(judged).or_else(|| named_house(judged, &self.local_house_readers)))
            .flatten();
        let admitted = match &house {
            Some(_) => None,
            None => self.verifier.check_grpc(path, request).await.map_err(|r| crate::principal::status(&r))?,
        };
        let reader = house.clone();
        let asked = Asked {
            method,
            judged: judged.cloned(),
            admitted: admitted.clone(),
            house,
            metadata: request.metadata().clone(),
            log,
        };
        let within = self.authorize_within.min(self.left(deadline));
        match self.clock.timeout(within, (self.authorize.0)(asked)).await {
            Ok(Ok(admit)) => {
                if let Some(house) = reader {
                    self.say_house_read(&house, path);
                }
                Ok((admitted, admit))
            }
            Ok(Err(why)) => Err(tonic::Status::permission_denied(format!("{}: {why}", refusal::UNAUTHORIZED))),
            Err(_) => Err(tonic::Status::unavailable(format!(
                "{}: the product's authorization didn't answer within {within:?}",
                refusal::UNAUTHORIZED,
            ))),
        }
    }

    /// An authorized house read, said under [`HOUSE_READS_TARGET`] at most once a minute per (identifier, method), with
    /// the count between (E m/41723).
    fn say_house_read(&self, house: &House, path: &str) {
        use crate::house_reads::Said;
        let said = self.house_reads.lock().unwrap_or_else(std::sync::PoisonError::into_inner).read(
            &house.identifier,
            path,
            self.clock.now_mono(),
        );
        let via = house.via.as_deref().unwrap_or("local");
        let by = house.by.name();
        match said {
            Said::First => tracing::info!(
                target: HOUSE_READS_TARGET,
                method = path,
                identifier = %house.identifier,
                via,
                by,
                "a house reader reads this product's log"
            ),
            Said::Counted { reads, over } => tracing::info!(
                target: HOUSE_READS_TARGET,
                method = path,
                identifier = %house.identifier,
                via,
                by,
                reads,
                over_secs = over.as_secs(),
                "a house reader read this product's log {reads} time(s) in {}s, and reads it again",
                over.as_secs()
            ),
            Said::Quiet => {}
        }
    }

    /// One read of the log for `bytes` (a wire request), under the reads cap, within what `deadline` has left and at
    /// most [`CALL_WITHIN`]: the wire's reply, or the refusal by name. Call's, and Events' one bounded read.
    #[allow(clippy::result_large_err)] // A tonic Status is the handler's own error, returned as is.
    async fn read_once(
        &self,
        bytes: Vec<u8>,
        deadline: Mono,
    ) -> Result<(Vec<u8>, crate::replica::Seen), tonic::Status> {
        let slot = Slot::take(&self.reading, self.calls_max, &self.closed).ok_or_else(|| {
            let said = format!(
                "{}: this product holds {} reads, the most it may; retry",
                refusal::EVENTS_CALL_BUSY,
                self.calls_max
            );
            busy(refusal::EVENTS_CALL_BUSY, said)
        })?;
        let log = self.log.clone();
        // The read's bound is an instant, never a span measured again at registration: what the call's one deadline
        // has left, at most CALL_WITHIN, so a clock that moves between the two can't push it past the deadline.
        let until = deadline.min(self.clock.now_mono() + CALL_WITHIN);
        let within = self.left(until);
        let clock = self.clock.clone();
        let read = tokio::task::spawn_blocking(move || {
            // Held while the thread reads, so a read past its bound still counts until it ends.
            let _slot = slot;
            // A held log is read as it is; one opened for each read waits outside its lock, so its writer never waits
            // on a caller's within (L m/31024); several are routed by the request's log. A read that found a writer
            // holding its log is busy, and one that couldn't be read at all is unreadable, each by name.
            let faced = log.faced(within, &clock);
            // Each wait ends a hop before the read's bound, so a replica behind the cursor says so inside the call (D
            // m/42395 (1)); the log it named and its refusal are seen, never parsed from the bytes.
            let reading = crate::replica::Reading::new(Arc::clone(&faced.face), log, Some((until, clock)));
            let reply = wire::serve(&reading, &bytes);
            let seen = reading.seen();
            match (faced.unreadable(), faced.busy()) {
                (Some(why), _) => Err(Unopened::Unreadable(why)),
                (None, Some(why)) => Err(Unopened::Busy(why)),
                (None, None) => Ok(Some((reply, seen))),
            }
        });
        match self.clock.timeout_at(until, read).await {
            Ok(Ok(Ok(Some((_, seen))))) if seen.behind.is_some() => {
                Err(self.said().behind(seen.behind.as_deref().unwrap_or_default(), seen.end))
            }
            Ok(Ok(Ok(Some((reply, seen))))) => Ok((reply, seen)),
            Ok(Ok(Ok(None))) => Err(tonic::Status::internal("the log was opened and its read never ran")),
            Ok(Ok(Err(Unopened::Busy(why)))) => Err(busy(
                refusal::EVENTS_CALL_BUSY,
                format!("{}: the log's writer holds it ({why}); retry", refusal::EVENTS_CALL_BUSY),
            )),
            Ok(Ok(Err(Unopened::Unreadable(why)))) => Err(tonic::Status::failed_precondition(format!(
                "{}: {why}; a retry won't read it",
                refusal::EVENTS_LOG_UNREADABLE
            ))),
            Ok(Err(e)) => Err(tonic::Status::internal(format!("the log's read ended: {e}"))),
            Err(_) => Err(tonic::Status::unavailable(format!(
                "{}: the log's read didn't answer within {within:?}, what the call's {FACE_WITHIN:?} had left",
                refusal::EVENTS_CALL_UNANSWERED
            ))),
        }
    }
    /// Where an `Events/Events` read starts: after the event at `after` ([`log_cursor`]'s `<log>:<offset>`), or the
    /// log's start for `<log>:` or, on a one-log face, an empty `after`. A cursor naming a log this face doesn't serve
    /// is `cursor-not-mine`, naming those it does; an empty one on a many-log face, `read-needs-its-log`.
    #[allow(clippy::result_large_err)] // A tonic Status is the handler's own error, returned as is.
    fn start_of(&self, after: &str) -> Result<Position, tonic::Status> {
        let (log, offset) = match after.rsplit_once(':') {
            None if after.is_empty() => match &self.log {
                crate::many::Logs::One(log) => (log.name().to_owned(), None),
                crate::many::Logs::Many { .. } => {
                    return Err(tonic::Status::invalid_argument(format!(
                        "{READ_NEEDS_ITS_LOG}: this face serves the logs {}: pass after = \"<log>:\" to read one from \
                         its start",
                        self.log.names()
                    )));
                }
            },
            Some((log, "")) => (log.to_owned(), None),
            Some((log, offset)) => match offset.parse::<u64>() {
                Ok(offset) => (log.to_owned(), Some(offset)),
                Err(_) => return Err(not_a_cursor(after)),
            },
            None => return Err(not_a_cursor(after)),
        };
        if !self.log.serves(&log) {
            return Err(tonic::Status::failed_precondition(format!(
                "{}: {after:?} names the log {log:?}, and this face serves {}",
                refusal::CURSOR_NOT_MINE,
                self.log.names()
            )));
        }
        let offset = offset.map_or(Some(0), |at| at.checked_add(1)).ok_or_else(|| not_a_cursor(after))?;
        Ok(Position { log, offset })
    }

    /// The log an `Events/Events` cursor asks of, for [`Asked::log`]: its `<log>:` prefix, or, empty on a one-log face,
    /// that log. Only named: [`Self::start_of`] refuses a cursor that isn't one, or a log not served, after the decision.
    fn asks_of(&self, after: &str) -> Option<String> {
        match (after.rsplit_once(':'), &self.log) {
            (Some((log, _)), _) => Some(log.to_owned()),
            (None, crate::many::Logs::One(one)) if after.is_empty() => Some(one.name().to_owned()),
            (None, _) => None,
        }
    }

    /// The log a wire request (Call's or Watch's) asks of, for [`Asked::log`], read by hydramq-events' own reader (rule
    /// 2): the log it names, or, naming none on a one-log face, that log. Bytes that aren't a request name none: the
    /// read refuses them in its own answer, as before.
    fn named_by(&self, request: &[u8]) -> Option<String> {
        match (hydramq_events::wire::request_log(request), &self.log) {
            (Ok(Some(log)), _) => Some(log),
            (Ok(None), crate::many::Logs::One(one)) => Some(one.name().to_owned()),
            (Ok(None), crate::many::Logs::Many { .. }) | (Err(_), _) => None,
        }
    }

    fn take_slot(&self) -> Option<Slot> {
        Slot::take(&self.open, self.watches_max, &self.closed)
    }
}

/// One watch's or read's place under its cap, freed when its thread ends.
struct Slot {
    open: Arc<AtomicUsize>,
    closed: Arc<Notify>,
}

impl Slot {
    /// A place under `max` in `open`, or `None` at the cap: compare-and-swap, never queued.
    fn take(open: &Arc<AtomicUsize>, max: usize, closed: &Arc<Notify>) -> Option<Slot> {
        let mut now = open.load(Ordering::SeqCst);
        loop {
            if now >= max {
                return None;
            }
            match open.compare_exchange(now, now + 1, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return Some(Slot { open: Arc::clone(open), closed: Arc::clone(closed) }),
                Err(seen) => now = seen,
            }
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.open.fetch_sub(1, Ordering::SeqCst);
        self.closed.notify_waiters();
    }
}

type WatchStream = Pin<Box<dyn Stream<Item = Result<pb::WatchFrame, tonic::Status>> + Send + 'static>>;

/// One Watch stream's host: the kernel's inputs gathered, its outputs done.
struct Watching {
    driver: Driver,
    frames: tokio::sync::mpsc::Receiver<Vec<u8>>,
    stopper: Stopper,
    log: Arc<dyn hydramq_events::Face>,
    clock: Clock,
    expires: Mono,
    until: Option<Mono>,
    revoke: Option<Revoke>,
    drain: Option<Ended>,
    pending: VecDeque<Result<pb::WatchFrame, tonic::Status>>,
    finished: bool,
    /// The face as the watch reads it, seen for a `replica-behind` refusal.
    reading: Arc<crate::replica::Reading>,
    said: crate::replica::ReadAt,
}

impl Watching {
    fn apply(&mut self, input: Input) {
        for out in self.driver.step(input) {
            match out {
                Output::Send(frame) => self.pending.push_back(Ok(pb::WatchFrame { frame })),
                Output::Stop => self.log.stop(&self.stopper),
                Output::End(End::Producer) if self.reading.seen().behind.is_some() => {
                    let seen = self.reading.seen();
                    let why = seen.behind.as_deref().unwrap_or_default();
                    self.pending.push_back(Err(self.said.behind(why, seen.end)));
                    self.finished = true;
                }
                Output::End(end) => {
                    if let Some(status) = status(end) {
                        self.pending.push_back(Err(status));
                    }
                    self.finished = true;
                }
            }
        }
    }

    async fn next_input(&mut self) -> Input {
        let armed = !matches!(self.driver.state(), crate::watch::State::Draining) && self.drain.is_some();
        let Watching { drain, clock, expires, until, revoke, frames, .. } = self;
        let input = tokio::select! {
            biased;
            () = async {
                match drain.as_mut() {
                    Some(asked) => asked.await,
                    None => std::future::pending().await,
                }
            }, if armed => Input::Drain,
            () = async {
                match revoke.as_ref() {
                    Some(revoke) => revoke.revoked().await,
                    None => std::future::pending().await,
                }
            } => Input::Revoked,
            () = async {
                match until {
                    Some(until) => clock.sleep_until(*until).await,
                    None => std::future::pending().await,
                }
            } => Input::Lapsed,
            () = clock.sleep_until(*expires) => Input::Expired,
            frame = frames.recv() => frame.map_or(Input::ProducerEnded, Input::Frame),
        };
        if input == Input::Drain {
            *drain = None;
        }
        input
    }
}

impl Drop for Watching {
    /// The consumer dropped the stream: the kernel stops the wire watch, unless it already has.
    fn drop(&mut self) {
        if !self.finished {
            self.apply(Input::ConsumerGone);
        }
    }
}

fn status(end: End) -> Option<tonic::Status> {
    match end {
        End::Draining => Some(tonic::Status::unavailable(refusal::DRAINING)),
        End::Expired => Some(crate::journal::Refusal::Expired.status()),
        End::Unauthorized => Some(tonic::Status::permission_denied(format!(
            "{}: the product's authorization for this stream ended",
            refusal::UNAUTHORIZED
        ))),
        End::Producer | End::ConsumerGone => None,
    }
}

/// An `Events/Events` cursor on a log face: the event's log and offset, `<log>:<offset>`. A log's name may hold a
/// `:`; the offset is what follows the last one.
#[must_use]
pub fn log_cursor(at: &Position) -> String {
    format!("{}:{}", at.log, at.offset)
}

/// The refusal of an empty `after` on a face of several logs: a read names its log.
pub const READ_NEEDS_ITS_LOG: &str = "read-needs-its-log";

fn not_a_cursor(after: &str) -> tonic::Status {
    tonic::Status::invalid_argument(format!(
        "{after:?} isn't a cursor of this face: <log>:<offset>, or <log>: for its start"
    ))
}

#[tonic::async_trait]
impl pb::events_server::Events for LogEvents {
    type EventsStream = EventStream;

    /// The Journal's stream, served from the log as one bounded read (O m/38880): every client of `Events/Events`, the
    /// flattened MCP `events` tool among them, reads a log-faced product unchanged. Authorized as a Call is
    /// ([`Method::Call`]), on this method's own path; then reads from `after` ([`log_cursor`]), at most
    /// [`wire::WATCH_MAX`] events and no wait, inside the call's one deadline, each event whose kind is asked (every
    /// kind when none is) streamed as `{ cursor: "<log>:<offset>", kind, payload: its canonical bytes }`, and the
    /// stream ends. Read on by passing the last cursor as `after`. A page holding none of the asked kinds is read past,
    /// page by page inside the deadline, so an empty answer is only ever the head; past the deadline it is
    /// `events-call-unanswered`, naming the cursor to read on from. A read of a compacted log's start begins at its
    /// floor.
    #[allow(clippy::result_large_err)] // A tonic Status is the stream's own item error, returned as is.
    async fn events(
        &self,
        request: tonic::Request<pb::EventsRequest>,
    ) -> Result<tonic::Response<Self::EventsStream>, tonic::Status> {
        self.declared()?;
        let deadline = self.clock.now_mono() + FACE_WITHIN;
        let log = self.asks_of(&request.get_ref().after);
        self.admit(EVENTS_METHOD, Method::Call, &request, log, deadline).await?;
        let asked = request.into_inner();
        let mut from = self.start_of(&asked.after)?;
        // Asked for its start ("<log>:" or empty), not past a cursor: a compacted start begins at the floor.
        let from_start = asked.after.is_empty() || asked.after.ends_with(':');
        let wanted = |kind: &str| asked.kinds.is_empty() || asked.kinds.iter().any(|k| k == kind);
        // Page by page inside the one deadline until a page holds an asked kind or the head is reached (D m/40656): a
        // page of only other kinds is never answered empty, which a caller would read as caught up at the head.
        let mut scanned: Option<Position> = None;
        let read_on = |scanned: &Option<Position>| {
            let on = scanned.as_ref().map_or_else(|| asked.after.clone(), log_cursor);
            tonic::Status::unavailable(format!(
                "{}: no event of the kinds asked within the call's {FACE_WITHIN:?}; read on from after = {on:?}",
                refusal::EVENTS_CALL_UNANSWERED
            ))
        };
        // The end the last page's read reached is said as read-at (D m/43021).
        let (matched, reached) = loop {
            if self.left(deadline).is_zero() {
                return Err(read_on(&scanned));
            }
            let ask = wire::read_request(&from, wire::WATCH_MAX, Duration::ZERO).map_err(|e| {
                tonic::Status::invalid_argument(format!("the cursor {:?} can't be asked: {e}", asked.after))
            })?;
            // A page's read the deadline cuts short says where to read on too, once a page was scanned (D m/40669):
            // else a caller retries from its first cursor and re-scans the same run every time.
            let (reply, seen) = match self.read_once(ask, deadline).await {
                Err(cut) if scanned.is_some() && cut.message().starts_with(refusal::EVENTS_CALL_UNANSWERED) => {
                    return Err(read_on(&scanned));
                }
                // Busy keeps its own name, retryable, and says where to read on too (D m/40700).
                Err(held) if scanned.is_some() && held.message().starts_with(refusal::EVENTS_CALL_BUSY) => {
                    let on = scanned.as_ref().map(log_cursor).unwrap_or_default();
                    return Err(busy(
                        refusal::EVENTS_CALL_BUSY,
                        format!("{}; read on from after = {on:?}", held.message()),
                    ));
                }
                read => read?,
            };
            match wire::read_reply(&reply) {
                Ok(Read::Events { events, next }) => {
                    let page_ended = events.is_empty();
                    scanned = events.last().map(|(at, _)| at.clone()).or(scanned);
                    let matched: Vec<_> = events.into_iter().filter(|(_, event)| wanted(&event.kind)).collect();
                    if !matched.is_empty() || page_ended {
                        break (matched, seen.end);
                    }
                    from = next;
                }
                Ok(Read::Compacted { floor }) if from_start && scanned.is_none() => {
                    from = Position { log: floor.log, offset: floor.offset.saturating_add(1) };
                }
                Ok(Read::Compacted { floor }) => {
                    return Err(tonic::Status::out_of_range(format!(
                        "{}: {} is at or below the log's floor; read the latest for the gap, then on from {}",
                        refusal::OUT_OF_RANGE,
                        asked.after,
                        log_cursor(&floor)
                    )));
                }
                Ok(Read::Renew { .. }) => return Err(tonic::Status::internal("a read answered a watch's renewal")),
                Err(e) => return Err(tonic::Status::unavailable(format!("the log's read was refused: {e}"))),
            }
        };
        let items: Vec<Result<pb::Event, tonic::Status>> = matched
            .into_iter()
            .map(|(at, event)| {
                hydramq_events::to_bytes(&event)
                    .map(|payload| pb::Event { cursor: log_cursor(&at), kind: event.kind.clone(), payload })
                    .map_err(|e| {
                        tonic::Status::internal(format!("an event at {} doesn't encode: {e}", log_cursor(&at)))
                    })
            })
            .collect();
        let mut response = tonic::Response::new(Box::pin(futures_util::stream::iter(items)) as EventStream);
        self.said().say(response.metadata_mut(), reached);
        Ok(response)
    }

    type WatchStream = WatchStream;

    async fn watch(
        &self,
        request: tonic::Request<pb::WatchRequest>,
    ) -> Result<tonic::Response<Self::WatchStream>, tonic::Status> {
        self.declared()?;
        let deadline = self.clock.now_mono() + FACE_WITHIN;
        let log = self.named_by(&request.get_ref().request);
        let (admitted, admit) = self.admit(WATCH_METHOD, Method::Watch, &request, log, deadline).await?;
        // A stream admitted without a token still ends within a token's life, so it re-opens, and is authorized
        // again, at least that often.
        let expires = admitted.map_or_else(
            || self.clock.now_mono() + Duration::from_millis(anemnez_extension::principal::MAX_TTL_MS),
            |a| a.expires,
        );
        let drain = request.extensions().get::<StreamEnd>().map(StreamEnd::ended);
        // A held log streams as it always has; one opened for each read streams through a ReRead, each read one open
        // and each wait outside the lock (L m/31024), the same Watching over it.
        let faced = self.log.faced(CALL_WITHIN, &self.clock);
        if !faced.sourced() {
            tracing::info!(log = %self.log.names(), "a watch re-reads on its beat alone: a log has no source of changes");
        }
        // Seen, so a replica behind the watch's cursor ends it Unavailable by name, not with a frame a router can't
        // route on; each wait is the watch's beat, its own bound.
        let reading = Arc::new(crate::replica::Reading::new(faced.face, self.log.clone(), None));
        let log: Arc<dyn Face> = Arc::clone(&reading) as Arc<dyn Face>;
        let bytes = request.into_inner().request;
        // Read the request before taking a thread for it.
        wire::watch(&log, &bytes).map_err(|e| tonic::Status::invalid_argument(e.to_string()))?;
        let slot = self.take_slot().ok_or_else(|| {
            let said = format!(
                "{}: this product holds {} watches, the most it may; retry, or read with Events/Call",
                refusal::EVENTS_WATCH_BUSY,
                self.watches_max
            );
            busy(refusal::EVENTS_WATCH_BUSY, said)
        })?;
        let (tx, frames) = tokio::sync::mpsc::channel(WATCH_BUFFER);
        let (said, stopper) = tokio::sync::oneshot::channel::<Stopper>();
        let watched = Arc::clone(&log);
        let seen = Arc::clone(&reading);
        std::thread::Builder::new()
            .name("events-watch".into())
            .spawn(move || {
                let _slot = slot;
                let Ok(watching) = wire::watch(&watched, &bytes) else { return };
                if said.send(watching.stopper()).is_err() {
                    return;
                }
                for frame in watching {
                    // The refusal's frame is the watch's last: its end is said as a status instead.
                    if seen.seen().behind.is_some() {
                        return;
                    }
                    if tx.blocking_send(frame).is_err() {
                        return;
                    }
                }
            })
            .map_err(|e| busy(refusal::EVENTS_WATCH_BUSY, format!("{}: {e}", refusal::EVENTS_WATCH_BUSY)))?;
        let stopper = stopper
            .await
            .map_err(|_| tonic::Status::internal("the watch ended before it began: its request didn't read"))?;
        let host = Watching {
            driver: Driver::new(),
            frames,
            stopper,
            log,
            clock: self.clock.clone(),
            expires,
            until: admit.until,
            revoke: admit.revoke,
            drain,
            pending: VecDeque::new(),
            finished: false,
            reading,
            said: self.said(),
        };
        // A one-log face's watch says where it reads at its open; a many-log face's log is the request's, which this
        // crate never parses, so its watch says it only in a replica-behind end.
        let opened_at = match &self.log {
            crate::many::Logs::One(one) => self.log.end_of(one.name()),
            crate::many::Logs::Many { .. } => None,
        };
        let said = self.said();
        let stream = futures_util::stream::unfold(host, |mut host| async move {
            loop {
                if let Some(item) = host.pending.pop_front() {
                    return Some((item, host));
                }
                if host.finished {
                    return None;
                }
                let input = host.next_input().await;
                host.apply(input);
            }
        });
        let mut response = tonic::Response::new(Box::pin(stream) as WatchStream);
        said.say(response.metadata_mut(), opened_at);
        Ok(response)
    }

    async fn call(
        &self,
        request: tonic::Request<pb::CallRequest>,
    ) -> Result<tonic::Response<pb::CallReply>, tonic::Status> {
        self.declared()?;
        let deadline = self.clock.now_mono() + FACE_WITHIN;
        let log = self.named_by(&request.get_ref().request);
        self.admit(CALL_METHOD, Method::Call, &request, log, deadline).await?;
        let (reply, seen) = self.read_once(request.into_inner().request, deadline).await?;
        let mut response = tonic::Response::new(pb::CallReply { reply });
        self.said().say(response.metadata_mut(), seen.end);
        Ok(response)
    }
}

/// The product's `Events` face: its Journal (retiring) or its own log.
pub enum EventsFace {
    /// A Journal behind `Events/Events`, refusing Call and Watch by name (retiring onto [`EventsFace::Log`]).
    Journal(crate::journal::EventsService),
    /// The product's own hydramq-events log behind Call and Watch.
    Log(LogEvents),
}

impl From<crate::journal::EventsService> for EventsFace {
    fn from(service: crate::journal::EventsService) -> Self {
        EventsFace::Journal(service)
    }
}

impl From<LogEvents> for EventsFace {
    fn from(log: LogEvents) -> Self {
        EventsFace::Log(log)
    }
}

#[tonic::async_trait]
impl pb::events_server::Events for EventsFace {
    type EventsStream = EventStream;

    async fn events(
        &self,
        request: tonic::Request<pb::EventsRequest>,
    ) -> Result<tonic::Response<Self::EventsStream>, tonic::Status> {
        match self {
            EventsFace::Journal(j) => j.events(request).await,
            EventsFace::Log(l) => l.events(request).await,
        }
    }

    type WatchStream = WatchStream;

    async fn watch(
        &self,
        request: tonic::Request<pb::WatchRequest>,
    ) -> Result<tonic::Response<Self::WatchStream>, tonic::Status> {
        match self {
            EventsFace::Journal(j) => j.watch(request).await,
            EventsFace::Log(l) => l.watch(request).await,
        }
    }

    async fn call(
        &self,
        request: tonic::Request<pb::CallRequest>,
    ) -> Result<tonic::Response<pb::CallReply>, tonic::Status> {
        match self {
            EventsFace::Journal(j) => j.call(request).await,
            EventsFace::Log(l) => l.call(request).await,
        }
    }
}
