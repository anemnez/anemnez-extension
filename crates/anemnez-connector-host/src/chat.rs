//! The chat send loop (CONNECTOR §1b; S's one-send-machine, M m/92407): one send of a chat message, from the API's ask
//! to what it came to, once for every chat connector (rule 2). Slack's and Telegram's `send` each kept this loop.
//!
//! A message is one or more parts, in order, each one call on the calls log (§1a) run by the call host through
//! [`Logged`]. The loop:
//!
//! - **refuses parts that share a key** before anything leaves (`parts-share-a-key`);
//! - **answers each part from the log first**, judged under its claim ([`Logged::stand`]): settled, it is what it came
//!   to; dropped, `call-dropped`; unread, the send stops `calls-unread`; another call's here, `in-flight`, touching
//!   nothing; a part there that isn't the part this send makes stops the send `part-differs`;
//! - **settles a crashed part by its kind**: one whose intent stands unanswered and that no call here holds crashed
//!   between its send and its answer. A kind that can't be read back settles it `unsettleable` now, under the claim,
//!   never sent again; one that reads back leaves it `unclear` for recovery, which reads it back; a method that settles
//!   by resending sends it again under a recovery's intent;
//! - **resends a target-state write** ([`settles`], the SDK's one reader of a method's `settle` and `target_from`): an
//!   unclear part of a method that declares `Resend`, its target named in this send's request, is sent again inside the
//!   send's one deadline, and a vendor's "not modified" is landed. A target field empty at the call refuses the resend
//!   by name (`no-target`), and the part settles as its kind says, as before;
//! - **asks the lead before the gate**, and **the gate once per send**, when the first part would leave, every part after
//!   it leaving under that grant;
//! - **keeps one deadline for the whole send**, each part's and the gate's what is left of it;
//! - **reads what a part came to from the log by value**, the run's own end only when nothing was written; a part that
//!   doesn't land stops the send, the parts before it said as landed.
//!
//! What stays the adapter's is its [`Message`]: its parts and their keys, its wire (the lead, the send, the read-back,
//! what a settled call came to, pacing), its gate's words, and whose a refusal is.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use anemnez_clock::{Clock, Host};
use anemnez_connector::call::{
    Call, CallPolicy, Kind, Marker, ReadBack, Refused, Request, Settled, Stamped, WriteKind,
};
use anemnez_connector::decide::{Decision, Unmet as Unmets};
use anemnez_extension::options::MethodOptions;
use anemnez_extension::settle::{self, Settle};

use crate::call_host::{self, Calls};
use crate::calls_log::{Body, CallsLog, Outcome, Stands};
use crate::decide_host::{self, Ask, Bounds, Consents};
use crate::logged::{Logged, Standing, Wire};

#[cfg(test)]
#[path = "chat_tests.rs"]
mod tests;

/// A part another call here is running: this send touched nothing.
pub const IN_FLIGHT: &str = "in-flight";
/// What to do about a part in flight.
pub const IN_FLIGHT_FIX: &str =
    "ask again once the first call has answered: this one touched nothing, and the first's outcome will stand";
/// A part that may have left unanswered, of a kind that can't be read back: nothing can say whether it landed (chat.v1's
/// `UNSETTLEABLE`, CHAT.md §4).
pub const UNSETTLEABLE: &str = "unsettleable";
/// What to do about an unsettleable part.
pub const UNSETTLEABLE_FIX: &str =
    "read the chat by hand: the part may have landed, and is never sent again; send what's missing under a new intent";
/// A part that may have left unanswered, of a kind that reads back: recovery reads it back and settles it.
pub const UNCLEAR: &str = "unclear";
/// What to do about an unclear part.
pub const UNCLEAR_FIX: &str =
    "ask again once recovery has read it back and settled it: nothing was sent again, and its outcome will stand";
/// A part on the log that isn't the part this send makes (E's should [a-resend-splits-alike]).
pub const PART_DIFFERS: &str = "part-differs";
/// What to do about a part that differs.
pub const PART_DIFFERS_FIX: &str = "send the rest under a new intent: the part on the calls log isn't the part this \
                                    send makes now, so nothing from it on was sent";
/// A send whose parts share a key (E's should [one-key-one-part]).
pub const PARTS_SHARE_A_KEY: &str = "parts-share-a-key";
/// What to do about parts that share a key.
pub const PARTS_SHARE_A_KEY_FIX: &str =
    "say it to the connector's owner: each part needs its own key; nothing was sent";
/// The calls log couldn't be read.
pub const CALLS_UNREAD: &str = "calls-unread";
/// A part whose records retention dropped.
pub const CALL_DROPPED: &str = "call-dropped";
/// A part that settled with nothing on the log.
pub const UNRECORDED: &str = "unrecorded";
/// A part whose bounds don't nest inside the caller's.
pub const BOUNDS_NOT_NESTED: &str = "bounds-not-nested";

/// Why a part didn't go: what is unmet, why, its fix, whose act that is, and the open card when the person is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unmet {
    pub name: String,
    pub why: String,
    pub fix: String,
    pub whose: String,
    pub card: Option<String>,
}

/// What a send came to, its parts in order: each landed part's [`Outcome::Sent`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Came<S> {
    /// Every part landed.
    Sent { parts: Vec<S> },
    /// A part didn't land, or nothing can say it did: every unmet precondition (never empty: consent's, each one, or the
    /// part's own refusal), and the parts before it that landed. The parts after it weren't sent.
    Refused { unmet: Vec<Unmet>, landed: Vec<S> },
}

/// One part of a send: its key on the calls log and its body, the intent's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part<B> {
    pub key: String,
    pub body: B,
}

/// One send, as the adapter makes it: its parts, each part's wire, its gate's words, and whose a refusal is.
pub trait Message: Sync {
    /// A part's body, kept on its intent.
    type Body: Body + Sync;
    /// What a landed part came to.
    type Said: Body + Sync;
    /// A part's wire.
    type Wire: Wire<Self::Said>;
    /// The method each part is, on its intent.
    fn method(&self) -> &str;
    /// The parts, in order, each with its own key.
    fn parts(&self) -> Vec<Part<Self::Body>>;
    /// The wire `part` goes out on: its lead is the bot's lease.
    fn wire(&self, part: &Part<Self::Body>) -> Self::Wire;
    /// What consent's gate judges: the method, target, resource, summary, bindings and args.
    fn ask(&self) -> Ask<'_>;
    /// Whose act a part's own refusal `name` is.
    fn whose(&self, name: &str) -> String;
    /// The method's options, as the product's descriptor checked them (`descriptor::check_descriptor`): how its unclear
    /// write settles (`settle`) and where its target is read from (`target_from`). None, the default: it settles by
    /// read-back, as every send did before.
    fn options(&self) -> Option<&MethodOptions> {
        None
    }
    /// This send's request field `name` by value (the method's `target_from`): none when it is absent. Asked only for the
    /// field the options name, so an adapter never chooses which field is the target.
    fn field(&self, name: &str) -> Option<String> {
        let _ = name;
        None
    }
}

/// How one send's parts settle: the connector's write kind, and the method's settle read at this call.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Settles {
    /// What a part is: a write, read back by its marker or not at all.
    pub kind: Kind,
    /// How an unclear part settles at this call: [`Settle::Resend`] only where the method declares it and this send's
    /// request names its target.
    pub settle: Settle,
    /// The name the method's declared settle was refused for at this call (`no-target`), when it was.
    pub refused: Option<&'static str>,
}

/// How `message`'s parts settle under `kind` (E's [one-reader]): the method's options read by the SDK's one reader
/// ([`settle::at_call`], which the descriptor check reads too), its target read by value from the request. A method
/// with no options, or one that says nothing, settles as `kind` says, as before ([safe-default]); a `Resend` whose
/// target field is empty or absent settles so too, its refusal named ([target-read-by-value]).
pub fn settles<M: Message>(kind: &Kind, message: &M) -> Settles {
    let Some(options) = message.options() else {
        return Settles { kind: kind.clone(), settle: Settle::ByReadBack, refused: None };
    };
    let target = options.target_from.as_deref().and_then(|field| message.field(field));
    match settle::at_call(options, target.as_deref()) {
        Ok(settle) => Settles { kind: kind.clone(), settle, refused: None },
        Err(name) => Settles { kind: kind.clone(), settle: Settle::ByReadBack, refused: Some(name) },
    }
}

/// A connector's sends: how a part settles, its bounds, and its gate's waits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Policy {
    /// What a part is: a write, read back by its marker or not at all.
    pub kind: Kind,
    /// Each part's bounds and retries; `bound_secs` less `margin` is the whole send's.
    pub call: CallPolicy,
    /// The longest the caller waits on one call: the send's whole bound sits inside it (rule 4, inner shorter).
    pub caller_within: Duration,
    /// The gate's read of the person's grants.
    pub read_within: Duration,
    /// The gate's wait on the person's card.
    pub ask_within: Duration,
}

/// Every send of one connector: through its calls log and consent's gate, on its clock.
pub struct Chat<B, S> {
    pub log: CallsLog<B, S>,
    /// The grants `decide_host` reads, and the cards it raises.
    pub consents: Arc<dyn Consents>,
    pub policy: Policy,
    pub clock: Clock,
}

/// Where a part stands before it runs, judged under its claim.
enum Judged<S> {
    /// No call yet: run it.
    New,
    /// It crashed unanswered, and its method resends: run it again as a recovery.
    Recover,
    /// What it came to, without running.
    Came(PartCame<S>),
}

/// What one part came to.
enum PartCame<S> {
    Sent(S),
    Refused { name: String, why: String, fix: String },
    Gated(Vec<Unmet>),
}

impl<B: Body + Sync, S: Body + Sync> Chat<B, S> {
    /// Send `message`: each part in order, each at most once, answered from the log where it is there.
    pub async fn send<M: Message<Body = B, Said = S>>(&self, message: &M) -> Came<S> {
        let parts = message.parts();
        if let Some(key) = shared_key(&parts) {
            let why = format!("{key} is the key of two parts of this send: the second would be answered as the first");
            return refused(message, PARTS_SHARE_A_KEY, why, PARTS_SHARE_A_KEY_FIX.into(), Vec::new());
        }
        // One deadline for the whole send, taken once: each part, and the gate, has what is left of it, so the parts
        // run inside the caller's call, never past it (S's one-deadline-per-send).
        let call = self.policy.call;
        let until = self.clock.now_host() + call.bound_secs.saturating_sub(call.margin);
        let settles = settles(&self.policy.kind, message);
        if let Some(name) = settles.refused {
            tracing::warn!(
                name,
                method = message.method(),
                "a resend was refused at this call: it settles by its kind"
            );
        }
        let mut grant = None;
        let mut landed = Vec::new();
        for part in parts {
            match self.part(message, part, (until, &settles), &mut grant).await {
                PartCame::Sent(said) => landed.push(said),
                PartCame::Refused { name, why, fix } => {
                    let why = match settles.refused {
                        Some(no) => format!("{why}; its resend was refused {no}: {}", settle::NO_TARGET_FIX),
                        None => why,
                    };
                    return refused(message, &name, why, fix, landed);
                }
                PartCame::Gated(unmet) => return Came::Refused { unmet, landed },
            }
        }
        Came::Sent { parts: landed }
    }

    /// One part: answered from the log when it is there, else sent once and read back from the log, every judgement
    /// under the part's claim.
    async fn part<M: Message<Body = B, Said = S>>(
        &self,
        message: &M,
        part: Part<B>,
        (until, settles): (Host, &Settles),
        grant: &mut Option<String>,
    ) -> PartCame<S> {
        let wire = message.wire(&part);
        let Part { key, body } = part;
        let call = Logged::new(wire, self.log.clone(), key, message.method().to_owned(), body, self.clock.clone());
        let recover = match self.judge(&call, settles.settle).await {
            Judged::New => false,
            Judged::Recover => true,
            Judged::Came(came) => return came,
        };
        // A bot this instance doesn't hold sends nothing and asks no one: said by name, before the gate.
        if call.wire().lead().is_none() {
            return PartCame::Refused {
                name: refused_name(&Refused::NotLeading).into(),
                why: format!("this instance doesn't lead {}'s bot", call.key()),
                fix: Refused::NotLeading.fix().into(),
            };
        }
        // Consent's gate, once a part would leave: once for the send, its grant carried to every part after.
        let granted = match grant.as_ref() {
            Some(granted) => granted.clone(),
            None => match self.gate(message, until).await {
                Ok(granted) => grant.insert(granted).clone(),
                Err(unmet) => return PartCame::Gated(unmet),
            },
        };
        let call = call.granted(granted);
        let request =
            Request { kind: settles.kind.clone(), idempotency_key: None, policy: self.policy.call, total_until: until };
        let machine = if recover {
            // Its intent's send is another run's: the settle window, were there one, starts now (rule 3).
            Call::recover(request, self.policy.caller_within, self.clock.now_host(), Stamped::Elsewhere)
        } else {
            Call::new(request, self.policy.caller_within)
        };
        let machine = machine.map(|machine| match settles.settle {
            Settle::Resend => machine.resending(),
            // By read-back, and a way the SDK adds later until this loop knows it: as every send did before.
            Settle::ByReadBack | _ => machine,
        });
        let settled = match machine {
            Ok(machine) => call_host::run(machine, &call, &self.clock).await,
            Err(why) => {
                return PartCame::Refused {
                    name: BOUNDS_NOT_NESTED.into(),
                    why: format!("{why:?}"),
                    fix: "say it to the connector's owner".into(),
                };
            }
        };
        self.ran(&call, &settled).await
    }

    /// What a part this call just ran came to, read from the log by value under its claim (E's musts
    /// [a-known-end-is-not-a-crash] and [unread-after-a-run-may-have-sent]). The run knows its end, so nothing here is a
    /// crash, and nothing is said unsent that may have left: an intent this call wrote that stands unanswered (its
    /// outcome's append refused, or late) is settled with what the run came to, once more, and answered from that; a log
    /// that doesn't answer is said as the run came to; nothing written is the run's own end.
    async fn ran<W: Wire<S>>(&self, call: &Logged<W, B, S>, settled: &Settled) -> PartCame<S> {
        let key = call.key();
        let Ok(stands) = call.stand().await else {
            // Unread, or (never, the claim being this call's) another's: what the run came to, as its wire says it.
            return came_of(call.wire().outcome_of(settled));
        };
        match stands {
            Stands::Unknown => run_came(settled),
            Stands::Settled(intent, _) | Stands::Unanswered(intent) if intent.body != *call.body() => differs(key),
            Stands::Settled(_, outcome) | Stands::AgedSettled(outcome) => came_of(outcome),
            Stands::Unanswered(_) if call.written_ms().is_some() => {
                if let Err(why) = call.append_outcome(settled).await {
                    tracing::warn!(%why, %key, "a part's outcome wasn't written again: it is said as the run came to");
                }
                match self.log.stands(key).await {
                    Ok(Stands::Settled(_, outcome)) => came_of(outcome),
                    Ok(_) | Err(_) => came_of(call.wire().outcome_of(settled)),
                }
            }
            // An intent this call didn't write: another's, crashed, as before the run.
            Stands::Unanswered(_) => self.crashed(call).await,
            Stands::Dropped => dropped::<B, S>(key),
        }
    }

    /// Where `call`'s part stands, judged while its claim is held (E's and M's musts, M m/94837): new when it's no
    /// call yet, and a crashed part of a method that resends (`settle`) is run again as a recovery.
    async fn judge<W: Wire<S>>(&self, call: &Logged<W, B, S>, settle: Settle) -> Judged<S> {
        let key = call.key();
        let stands = match call.stand().await {
            Ok(stands) => stands,
            Err(Standing::InFlight) => {
                return Judged::Came(PartCame::Refused {
                    name: IN_FLIGHT.into(),
                    why: format!("{key} is being sent now by another call"),
                    fix: IN_FLIGHT_FIX.into(),
                });
            }
            Err(Standing::Unread(why)) => {
                return Judged::Came(PartCame::Refused {
                    name: CALLS_UNREAD.into(),
                    why: format!("the calls log couldn't be read: {why}"),
                    fix: "ask again: nothing was sent".into(),
                });
            }
        };
        let ours = call.body();
        Judged::Came(match stands {
            Stands::Unknown => return Judged::New,
            Stands::Settled(intent, _) | Stands::Unanswered(intent) if intent.body != *ours => differs(key),
            Stands::Settled(_, outcome) | Stands::AgedSettled(outcome) => came_of(outcome),
            Stands::Unanswered(_) if settle == Settle::Resend => return Judged::Recover,
            Stands::Unanswered(_) => self.crashed(call).await,
            Stands::Dropped => dropped::<B, S>(key),
        })
    }

    /// A part whose intent stands unanswered while `call` holds its claim: it crashed between its send and its
    /// answer. Its kind says what it is: unsettleable now where it can't be read back, settled under the claim as a
    /// recovery and never sent again; unclear where it can, recovery's to read back.
    async fn crashed<W: Wire<S>>(&self, call: &Logged<W, B, S>) -> PartCame<S> {
        let key = call.key();
        if reads_back(&self.policy.kind) {
            return PartCame::Refused {
                name: UNCLEAR.into(),
                why: format!("{key} stands unanswered: it may have landed, and recovery reads it back"),
                fix: UNCLEAR_FIX.into(),
            };
        }
        let settled = Settled::Refused(Refused::Unsettleable);
        call.recovers();
        if let Err(why) = call.append_outcome(&settled).await {
            tracing::warn!(%why, %key, "an unanswered part's settling wasn't written: it is unsettleable still");
        }
        match self.log.stands(key).await {
            Ok(Stands::Settled(_, outcome)) => came_of(outcome),
            Ok(_) | Err(_) => PartCame::Refused {
                name: UNSETTLEABLE.into(),
                why: format!("{key} stands unanswered and can't be read back: it may have landed"),
                fix: UNSETTLEABLE_FIX.into(),
            },
        }
    }

    /// Consent's gate (`decide_host`, the SDK's one judge of every write): the grant a send leaves under, or every
    /// unmet precondition, a silent or unwired consent named in a refused grant's why.
    async fn gate<M: Message>(&self, message: &M, until: Host) -> Result<String, Vec<Unmet>> {
        let policy = &self.policy;
        let bounds =
            Bounds { read_within: policy.read_within, ask_within: policy.ask_within, until, keep: policy.call.bound };
        let decided = decide_host::decided(self.consents.as_ref(), message.ask(), bounds, &self.clock).await;
        match decided.decision {
            Decision::Allow { grant, .. } => Ok(grant),
            Decision::Refuse(unmet) => Err(unmet.iter().map(|unmet| unmet_of(unmet, &decided.said)).collect()),
        }
    }
}

/// The first key two of `parts` share.
fn shared_key<B>(parts: &[Part<B>]) -> Option<&str> {
    let mut seen = HashSet::new();
    parts.iter().map(|part| part.key.as_str()).find(|key| !seen.insert(*key))
}

/// Whether a crashed part of `kind` can be read back, so it is recovery's rather than unsettleable now: a write that
/// carries a marker and has a read-back, as the call machine settles one (`WriteKind`'s settleable).
fn reads_back(kind: &Kind) -> bool {
    match kind {
        Kind::Write(WriteKind {
            marker: Marker::Declared(_),
            read_back: ReadBack::Consistent | ReadBack::Lagging { .. },
        }) => true,
        Kind::Write(WriteKind { marker: Marker::None | Marker::Declared(_), read_back: _ }) | Kind::Read => false,
    }
}

fn refused<M: Message, S>(message: &M, name: &str, why: String, fix: String, landed: Vec<S>) -> Came<S> {
    let unmet = Unmet { name: name.to_owned(), why, fix, whose: message.whose(name), card: None };
    Came::Refused { unmet: vec![unmet], landed }
}

fn dropped<B, S>(key: &str) -> PartCame<S> {
    PartCame::Refused {
        name: CALL_DROPPED.into(),
        why: format!("{key}'s records aged out of the calls log: it may have landed"),
        fix: Stands::<B, S>::DROPPED_FIX.into(),
    }
}

fn differs<S>(key: &str) -> PartCame<S> {
    PartCame::Refused {
        name: PART_DIFFERS.into(),
        why: format!("{key} on the calls log isn't the part this send makes: its body differs"),
        fix: PART_DIFFERS_FIX.into(),
    }
}

/// An outcome on the log, as a part's: a refusal's name is its `why` up to the first `:` (`<name>: <words>`, or the
/// bare name).
fn came_of<S>(outcome: Outcome<S>) -> PartCame<S> {
    match outcome {
        Outcome::Sent(said) => PartCame::Sent(said),
        Outcome::Refused { why, fix } => {
            let name = why.split(':').next().unwrap_or(&why).trim().to_owned();
            PartCame::Refused { name, why, fix }
        }
    }
}

/// A run that wrote nothing: its refusal, by the machine's name.
fn run_came<S>(settled: &Settled) -> PartCame<S> {
    match settled {
        // A Done with no intent written can't be: said, never taken as landed.
        Settled::Done(_) => PartCame::Refused {
            name: UNRECORDED.into(),
            why: "the part settled with nothing on the calls log".into(),
            fix: "say it to the connector's owner".into(),
        },
        Settled::Refused(refused) => PartCame::Refused {
            name: refused_name(refused).into(),
            why: format!("{refused:?}"),
            fix: refused.fix().into(),
        },
    }
}

/// The call machine's refusal, by its name on the wire.
#[must_use]
pub fn refused_name(refused: &Refused) -> &'static str {
    match refused {
        Refused::Deposed { .. } => "deposed",
        Refused::NotLeading => "not-leading",
        Refused::FenceTooShort { .. } => "fence-too-short",
        Refused::Vendor { .. } => "vendor-refused",
        Refused::Lost { .. } => "lost",
        Refused::UnclearNamed { .. } => "unclear-named",
        Refused::Unsettleable => UNSETTLEABLE,
        Refused::GaveUp { .. } => "gave-up",
        Refused::PastBound { .. } => "past-bound",
        // A refusal the SDK adds later is still a refusal: said by the machine's words in `why`.
        _ => "refused",
    }
}

/// One of decide's unmet preconditions as a send says it, with what the gate couldn't read (`said`) in a refused
/// grant's why, so an unwired or silent consent is named, never a bare `no-grant`.
#[must_use]
pub fn unmet_of(unmet: &Unmets, said: &[String]) -> Unmet {
    let (name, card) = match unmet {
        Unmets::NoGrant { .. } => ("no-grant", None),
        Unmets::GrantAsks { card } => ("grant-asks", Some(card.clone())),
        Unmets::NoBinding { .. } => ("no-binding", None),
        Unmets::TwoBindings { .. } => ("two-bindings", None),
        Unmets::CrossesRegistry { .. } => ("crosses-registry", None),
        Unmets::NeedsVerified { .. } => ("needs-verified", None),
        Unmets::TitleUnmatched { .. } => ("title-unmatched", None),
        Unmets::TitleUnchecked { .. } => ("title-unchecked", None),
        Unmets::PersonActOnly { .. } => ("person-act-only", None),
        Unmets::WordsNotAllowed { .. } => ("words-not-allowed", None),
        _ => ("unmet", None),
    };
    let why = if matches!(unmet, Unmets::NoGrant { .. }) && !said.is_empty() {
        said.join("; ")
    } else {
        format!("{unmet:?}")
    };
    Unmet { name: name.to_owned(), why, fix: unmet.fix(), whose: unmet.whose().to_owned(), card }
}
