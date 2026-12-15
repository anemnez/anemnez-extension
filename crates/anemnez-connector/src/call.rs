//! call: one outbound request, from built to settled (CONNECTOR.md §1, approved by D m/65027).
//!
//! The host sends and reads; this decides what each answer means. A Write is fenced twice before it
//! leaves (the intent append under the holder's term, and the holder's leading-until covering the
//! request's bound), an unanswered Write is `Unclear` and settles only by a read-back that matches the
//! write's own marker (rule 5), and the whole call ends by `total_until` (rule 4). A write to a target state the
//! vendor makes idempotent ([`Call::resending`]) settles its `Unclear` by sending again instead, inside the same bound.

use std::time::Duration;

use anemnez_clock::{Backoff, Host};

/// How a write's landing is told by value (D's [ours-is-decidable]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Marker {
    /// Nothing of ours is in the written value: an `Unclear` can't be settled.
    None,
    /// Something of ours is (a hidden trailer, a label, a field, the chain's record of the act), named
    /// for what the connector says.
    Declared(String),
}

/// How a write is read back (D's [read-back-is-consistent]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadBack {
    /// A GET by id or by key: `Absent` is believed at once.
    Consistent,
    /// Only a lagging read exists: `Absent` counts only once `settle` has passed since the last send.
    Lagging { settle: Duration },
    /// No read-back: an `Unclear` can't be settled.
    None,
}

/// A write method's declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteKind {
    pub marker: Marker,
    pub read_back: ReadBack,
}

impl WriteKind {
    fn settleable(&self) -> bool {
        let marked = match self.marker {
            Marker::None => false,
            Marker::Declared(_) => true,
        };
        let readable = match self.read_back {
            ReadBack::Consistent | ReadBack::Lagging { .. } => true,
            ReadBack::None => false,
        };
        marked && readable
    }
}

/// Read or Write. The holder covers writes only: a Read is never fenced and writes no intent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Read,
    Write(WriteKind),
}

/// One call's bounds and retries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallPolicy {
    /// The most one send may take.
    pub bound: Duration,
    /// Sends past the first, at most.
    pub attempts: u32,
    /// Kept clear of the fence's end.
    pub margin: Duration,
    /// A send with less than this left inside the fence is refused, not sent short.
    pub min_bound: Duration,
    /// The method's own `bound_secs` (CONTRACT §1): `bound` is inside it.
    pub bound_secs: Duration,
    pub backoff: Backoff,
}

/// A call as the adapter builds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub kind: Kind,
    pub idempotency_key: Option<String>,
    pub policy: CallPolicy,
    /// The whole bound the caller gave the call (D's [a-call-has-a-total-bound]).
    pub total_until: Host,
}

/// A request that can't be built, said by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildError {
    /// `bound < bound_secs < agora_timeout` doesn't hold (rule 4: inner shorter).
    BoundsNotNested { bound: Duration, bound_secs: Duration, agora_timeout: Duration },
    /// Only a Write leaves an intent to recover; a Read has nothing to settle.
    NotAWrite,
}

/// What came back, classified by the adapter; what it means is decided here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Ok,
    /// A limit held the request; it may go at `until` (the rate machine's gate).
    Throttled {
        until: Host,
    },
    /// 4xx. `conflict`: a 409, or a 422 saying the thing already exists.
    ClientError {
        code: u16,
        conflict: bool,
    },
    /// 5xx.
    ServerError {
        code: u16,
    },
}

/// What a read-back found, matched on the write's marker, never its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// Our marker is there: it landed.
    Ours,
    /// Nothing of that key: it didn't (subject to a lagging read's settle window).
    Absent,
    /// Another value stands where ours would: lost, named (a PR from that head without our call id).
    Theirs { named: String },
    /// A thing of that key with no record of ours: never taken over (a repo we never recorded creating).
    Unrecognized { named: String },
    /// The read itself didn't answer plainly.
    Unclear,
}

/// The events a host hands in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Start,
    IntentAppended,
    IntentRefused {
        why: String,
    },
    Answered(Answer),
    /// Failed before the request left (connect refused, DNS, TLS).
    NotSent {
        why: String,
    },
    /// Failed after the request may have left.
    Lost {
        why: String,
    },
    ReadBack(Found),
    /// A deadline may have passed.
    Tick,
}

/// What the host hands in with every event: the time, the holder's fence and a random draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct At {
    pub now: Host,
    /// The holder's leading-until on Host, or none if this process doesn't lead.
    pub fence: Option<Host>,
    pub jitter: u32,
}

/// What the host must do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Append the intent record to the registry's chain under the holder's term, as a fenced append.
    /// `supersedes`: this call was recovered, so the record names the unanswered intent it replaces, and one
    /// outcome closes both (D's should, m/65112): a later recovery never settles the old one again.
    AppendIntent {
        supersedes: bool,
    },
    Send {
        bound: Duration,
        idempotency_key: Option<String>,
    },
    SendReadBack {
        bound: Duration,
    },
    /// Append the call's settled outcome (a Write's second record; a Read's one).
    AppendOutcome {
        outcome: Settled,
    },
}

/// How a call landed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Landed {
    Answered,
    ReadBack,
}

/// Why a call was refused (D's should: one enum, each cause named).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refused {
    /// The intent append was refused: another holder's term.
    Deposed { why: String },
    /// This process doesn't lead, or its fence has passed.
    NotLeading,
    /// The fence leaves less than `min_bound`.
    FenceTooShort { left: Duration },
    /// The vendor refused, on a first attempt.
    Vendor { code: u16 },
    /// Another value stands where ours would.
    Lost { named: String },
    /// A thing of that key we have no record of: never taken over.
    UnclearNamed { named: String },
    /// Unclear, and the write kind can't be read back.
    Unsettleable,
    /// Out of attempts.
    GaveUp { last: String },
    /// Past the caller's whole bound.
    PastBound { last: String },
}

impl Refused {
    /// What to do about it (rule 15).
    pub fn fix(&self) -> &'static str {
        match self {
            Refused::Deposed { .. } | Refused::NotLeading => "send through the registry's current holder",
            Refused::FenceTooShort { .. } => "retry once the holder has renewed its lease",
            Refused::Vendor { .. } => "the vendor refused the request: read its code and change the request",
            Refused::Lost { .. } => "another value stands: read it, and decide whether to write again",
            Refused::UnclearNamed { .. } => "a person decides whether the named thing is ours",
            Refused::Unsettleable => "read the vendor by hand: this write kind carries no marker or read-back",
            Refused::GaveUp { .. } => "the vendor kept failing: try later",
            Refused::PastBound { .. } => "the caller's bound passed: ask again with a longer one, or later",
        }
    }
}

/// A call's end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Settled {
    Done(Landed),
    Refused(Refused),
}

/// What comes after a wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Send,
    ReadBack,
}

/// Where a call stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Built,
    /// A Write's intent append in flight, then `then`.
    Intending {
        then: Next,
    },
    Waiting {
        until: Host,
        then: Next,
    },
    Sent {
        deadline: Host,
        fence: Option<Host>,
    },
    /// A Write sent and not plainly answered. Never Lost or Done (rule 5).
    Unclear {
        why: String,
    },
    Reading {
        deadline: Host,
        fence: Option<Host>,
    },
    Settled(Settled),
}

/// The call machine.
#[derive(Clone, Debug)]
pub struct Call {
    request: Request,
    state: State,
    /// Sends so far, the first included.
    sends: u32,
    /// This machine appended the intent under its holder's term.
    intent: bool,
    /// The last send left without a clear answer, so the act may have landed.
    maybe_landed: bool,
    /// The call has been Unclear at least once: a conflict after it may be our own write.
    after_unclear: bool,
    last_sent: Option<Host>,
    /// Sends that followed an Unclear, for the invariants.
    resends_after_unclear: u32,
    /// The earliest a lagging read's Absent may lead to a resend.
    resend_floor: Option<Host>,
    /// Built by `recover`: its first intent supersedes the unanswered one.
    recovered: bool,
    /// A target-state write the vendor makes idempotent ([`Call::resending`]): its `Unclear` is sent again.
    resends: bool,
}

/// Where a recovered intent's send was stamped (D's [recovered-sent-at-is-not-another-hosts-host]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stamped {
    /// On this host, in this boot: its Host reading compares with ours.
    Here(Host),
    /// On another host, or in another boot: its Host reading means nothing here (rule 3), so the settle window
    /// starts at the recovering holder's now.
    Elsewhere,
}

impl Call {
    /// A new call. Refused unless `bound < bound_secs < agora_timeout` (rule 4).
    pub fn new(request: Request, agora_timeout: Duration) -> Result<Call, BuildError> {
        let p = &request.policy;
        if !(p.bound < p.bound_secs && p.bound_secs < agora_timeout) {
            return Err(BuildError::BoundsNotNested { bound: p.bound, bound_secs: p.bound_secs, agora_timeout });
        }
        Ok(Call {
            request,
            state: State::Built,
            sends: 0,
            intent: false,
            maybe_landed: false,
            after_unclear: false,
            last_sent: None,
            resends_after_unclear: 0,
            resend_floor: None,
            recovered: false,
            resends: false,
        })
    }

    /// A Write whose intent is on the chain with no outcome: after a crash, or under a new holder (D's
    /// [new-holder-settles-first]). It starts `Unclear` and settles by read-back before anything resends,
    /// under this holder's own intent.
    pub fn recover(request: Request, agora_timeout: Duration, now: Host, stamped: Stamped) -> Result<Call, BuildError> {
        if let Kind::Read = request.kind {
            return Err(BuildError::NotAWrite);
        }
        let mut call = Call::new(request, agora_timeout)?;
        call.sends = 1;
        call.maybe_landed = true;
        call.after_unclear = true;
        call.recovered = true;
        call.last_sent = Some(match stamped {
            Stamped::Here(sent_at) => sent_at,
            Stamped::Elsewhere => now,
        });
        call.state = State::Unclear { why: "an intent with no outcome".into() };
        Ok(call)
    }

    /// Whether this call recovers an unanswered intent ([`Call::recover`]): its host tells the calls it runs, so an
    /// adapter never has to remember (E's should [recover-says-it-once]).
    #[must_use]
    pub fn recovered(&self) -> bool {
        self.recovered
    }

    /// This Write settles its `Unclear` by sending again (CONNECTOR.md §1, [a-target-state-write-settles-by-resending]):
    /// a write to a target state the vendor makes idempotent (Slack's `chat.update` with the same text, Telegram's
    /// `editMessageText`, which answers "message is not modified" when the text is already there), never a send, a post
    /// or any create. Its `Unclear` is never read back and never `Unsettleable`: it waits on Backoff and sends again with
    /// the same idempotency key, each send a retry counted against `attempts`, all inside `total_until`. A conflict
    /// answer (the adapter's reading of "not modified": the target state already stands) is `Done(Answered)`. Past the
    /// whole bound the call is `PastBound`, its intent left unanswered on the chain as any unclear write's. The host
    /// asks it only of a method that declares it with its target, read by value at the call (the SDK's
    /// `anemnez_extension::settle`): a Read is unchanged by it.
    #[must_use]
    pub fn resending(mut self) -> Call {
        self.resends = self.write_kind().is_some();
        self
    }

    /// Whether an `Unclear` on this call is sent again ([`Call::resending`]) rather than read back.
    #[must_use]
    pub fn resends(&self) -> bool {
        self.resends
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// The earliest instant this call needs a `Tick`: its own wait or answer due, and the whole bound.
    pub fn deadline(&self) -> Option<Host> {
        let own = match &self.state {
            State::Waiting { until, .. } => Some(*until),
            State::Sent { deadline, .. } | State::Reading { deadline, .. } => Some(*deadline),
            State::Built | State::Intending { .. } | State::Unclear { .. } => None,
            State::Settled(_) => return None,
        };
        Some(own.map_or(self.request.total_until, |own| own.min(self.request.total_until)))
    }

    fn write_kind(&self) -> Option<&WriteKind> {
        match &self.request.kind {
            Kind::Read => None,
            Kind::Write(kind) => Some(kind),
        }
    }

    fn describe(&self) -> String {
        format!("{:?} after {} send(s)", self.state, self.sends)
    }

    /// One event. Returns what the host must start.
    pub fn step(&mut self, at: At, event: Event) -> Vec<Action> {
        let mut actions = Vec::new();
        if let State::Settled(_) = self.state {
            return actions;
        }
        if at.now >= self.request.total_until {
            let last = self.describe();
            self.settle(&mut actions, Settled::Refused(Refused::PastBound { last }));
            return actions;
        }
        match (self.state.clone(), event) {
            (State::Built, Event::Start) => self.go_send(&mut actions, at),
            (State::Intending { then }, Event::IntentAppended) => {
                self.intent = true;
                match then {
                    Next::Send => self.go_send(&mut actions, at),
                    Next::ReadBack => self.go_read_back(&mut actions, at),
                }
            }
            (State::Intending { .. }, Event::IntentRefused { why }) => {
                self.settle(&mut actions, Settled::Refused(Refused::Deposed { why }));
            }
            (State::Sent { .. }, Event::Answered(answer)) => self.answered(&mut actions, at, answer),
            (State::Sent { .. }, Event::NotSent { .. }) => {
                self.maybe_landed = false;
                self.retry(&mut actions, at);
            }
            (State::Sent { .. }, Event::Lost { why }) => self.unanswered(&mut actions, at, why),
            (State::Sent { deadline, .. }, Event::Tick) if at.now >= deadline => {
                self.unanswered(&mut actions, at, "no answer within the bound".into());
            }
            (State::Reading { .. }, Event::ReadBack(found)) => self.found(&mut actions, at, found),
            (State::Reading { deadline, .. }, Event::Tick) if at.now >= deadline => {
                self.found(&mut actions, at, Found::Unclear);
            }
            (State::Waiting { until, then }, Event::Tick) if at.now >= until => match then {
                Next::Send => self.go_send(&mut actions, at),
                Next::ReadBack => self.go_read_back(&mut actions, at),
            },
            (State::Unclear { .. }, Event::Start | Event::Tick) => self.settle_unclear(&mut actions, at),
            // Anything else is out of turn for its state and changes nothing: a late answer to a request
            // already given up on, a tick before a deadline, a second Start.
            (
                State::Built
                | State::Intending { .. }
                | State::Waiting { .. }
                | State::Sent { .. }
                | State::Unclear { .. }
                | State::Reading { .. }
                | State::Settled(_),
                Event::Start
                | Event::IntentAppended
                | Event::IntentRefused { .. }
                | Event::Answered(_)
                | Event::NotSent { .. }
                | Event::Lost { .. }
                | Event::ReadBack(_)
                | Event::Tick,
            ) => {}
        }
        debug_assert!(self.check().is_ok(), "{:?}", self.check());
        actions
    }

    /// Send now, or first fence a Write.
    fn go_send(&mut self, actions: &mut Vec<Action>, at: At) {
        if self.write_kind().is_some() && !self.intent {
            self.state = State::Intending { then: Next::Send };
            actions.push(Action::AppendIntent { supersedes: self.recovered });
            return;
        }
        if let Some(floor) = self.resend_floor
            && at.now < floor
        {
            self.state = State::Waiting { until: floor, then: Next::Send };
            return;
        }
        let Some((bound, fence)) = self.bound(actions, at) else { return };
        if self.after_unclear {
            self.resends_after_unclear += 1;
        }
        self.sends += 1;
        self.maybe_landed = self.write_kind().is_some();
        self.last_sent = Some(at.now);
        self.state = State::Sent { deadline: at.now.plus(bound), fence };
        actions.push(Action::Send { bound, idempotency_key: self.request.idempotency_key.clone() });
    }

    /// An `Unclear` Write: sent again when it resends ([`Call::resending`]), else read back by its marker.
    fn settle_unclear(&mut self, actions: &mut Vec<Action>, at: At) {
        if self.resends {
            self.retry(actions, at);
        } else {
            self.go_read_back(actions, at);
        }
    }

    /// Read back by the write's marker, fenced as a send is.
    fn go_read_back(&mut self, actions: &mut Vec<Action>, at: At) {
        match self.write_kind() {
            Some(kind) if kind.settleable() => {}
            Some(_) | None => {
                self.settle(actions, Settled::Refused(Refused::Unsettleable));
                return;
            }
        }
        let Some((bound, fence)) = self.bound(actions, at) else { return };
        self.state = State::Reading { deadline: at.now.plus(bound), fence };
        actions.push(Action::SendReadBack { bound });
    }

    /// This send's bound: inside the policy, the caller's whole bound and, for a Write, the fence less its
    /// margin. None (and settled) when the fence refuses.
    fn bound(&mut self, actions: &mut Vec<Action>, at: At) -> Option<(Duration, Option<Host>)> {
        let p = self.request.policy;
        let mut bound = p.bound.min(self.request.total_until.saturating_since(at.now));
        if self.write_kind().is_some() {
            let fence = match at.fence {
                Some(fence) if fence > at.now => fence,
                Some(_) | None => {
                    self.settle(actions, Settled::Refused(Refused::NotLeading));
                    return None;
                }
            };
            let left = fence.saturating_since(at.now).saturating_sub(p.margin);
            if left < p.min_bound {
                self.settle(actions, Settled::Refused(Refused::FenceTooShort { left }));
                return None;
            }
            bound = bound.min(left);
            return Some((bound, Some(fence)));
        }
        Some((bound, None))
    }

    fn answered(&mut self, actions: &mut Vec<Action>, at: At, answer: Answer) {
        match answer {
            Answer::Ok => {
                self.maybe_landed = false;
                self.settle(actions, Settled::Done(Landed::Answered));
            }
            Answer::Throttled { until } => {
                // Held, not failed: no attempt spent, and the whole bound still holds (D's
                // [a-call-has-a-total-bound]).
                self.maybe_landed = false;
                self.sends = self.sends.saturating_sub(1);
                self.state = State::Waiting { until: until.min(self.request.total_until), then: Next::Send };
            }
            Answer::ClientError { conflict: true, .. } if self.resends => {
                // A target state that already stands ("message is not modified"): landed, by value.
                self.maybe_landed = false;
                self.settle(actions, Settled::Done(Landed::Answered));
            }
            Answer::ClientError { code, conflict } => {
                if conflict && self.after_unclear && self.write_kind().is_some() {
                    // It may be our own earlier write (D's [conflict-after-unclear-reads-back]).
                    self.state = State::Unclear { why: format!("{code} after an unclear send") };
                    self.go_read_back(actions, at);
                } else {
                    self.maybe_landed = false;
                    self.settle(actions, Settled::Refused(Refused::Vendor { code }));
                }
            }
            Answer::ServerError { code } => self.unanswered(actions, at, format!("server error {code}")),
        }
    }

    /// No plain answer: a Read retries; a Write is Unclear and reads back.
    fn unanswered(&mut self, actions: &mut Vec<Action>, at: At, why: String) {
        if self.write_kind().is_none() {
            self.retry(actions, at);
            return;
        }
        self.after_unclear = true;
        self.state = State::Unclear { why };
        self.settle_unclear(actions, at);
    }

    fn found(&mut self, actions: &mut Vec<Action>, at: At, found: Found) {
        match found {
            Found::Ours => {
                self.maybe_landed = false;
                self.settle(actions, Settled::Done(Landed::ReadBack));
            }
            Found::Absent => {
                if let (Some(WriteKind { read_back: ReadBack::Lagging { settle }, .. }), Some(sent)) =
                    (self.write_kind(), self.last_sent)
                {
                    let floor = sent.plus(*settle);
                    if at.now < floor {
                        // Not believed yet: read again once the window has passed.
                        self.state = State::Waiting { until: floor, then: Next::ReadBack };
                        return;
                    }
                }
                self.maybe_landed = false;
                self.retry(actions, at);
            }
            Found::Theirs { named } => {
                self.maybe_landed = false;
                self.settle(actions, Settled::Refused(Refused::Lost { named }));
            }
            Found::Unrecognized { named } => {
                self.maybe_landed = false;
                self.settle(actions, Settled::Refused(Refused::UnclearNamed { named }));
            }
            Found::Unclear => {
                let wait = self.request.policy.backoff.next_delay(self.sends, at.jitter);
                self.state = State::Waiting { until: at.now.plus(wait), then: Next::ReadBack };
            }
        }
    }

    /// Wait on Backoff, then send again; out of attempts, give up.
    fn retry(&mut self, actions: &mut Vec<Action>, at: At) {
        if self.sends > self.request.policy.attempts {
            let last = self.describe();
            self.settle(actions, Settled::Refused(Refused::GaveUp { last }));
            return;
        }
        let wait = self.request.policy.backoff.next_delay(self.sends.saturating_sub(1), at.jitter);
        let mut until = at.now.plus(wait);
        if let (Some(WriteKind { read_back: ReadBack::Lagging { settle }, .. }), Some(sent)) =
            (self.write_kind(), self.last_sent)
        {
            let floor = sent.plus(*settle);
            self.resend_floor = Some(floor);
            until = until.max(floor);
        }
        self.state = State::Waiting { until, then: Next::Send };
    }

    /// Settle, writing the outcome unless the act may have landed unseen: then the intent stays
    /// unanswered on the chain, for the next settle by read-back.
    fn settle(&mut self, actions: &mut Vec<Action>, settled: Settled) {
        let record = !(self.maybe_landed && self.write_kind().is_some());
        if record {
            actions.push(Action::AppendOutcome { outcome: settled.clone() });
        }
        self.state = State::Settled(settled);
    }

    /// The invariants (CONNECTOR.md §1), for the proofs.
    pub fn check(&self) -> Result<(), String> {
        let p = self.request.policy;
        if self.sends > p.attempts + 1 {
            return Err(format!("{} sends, past {} attempts", self.sends, p.attempts));
        }
        if let Some(deadline) = self.deadline()
            && deadline > self.request.total_until
        {
            return Err(format!("deadline {deadline:?} past total_until"));
        }
        if let Kind::Write(kind) = &self.request.kind
            && !kind.settleable()
            && !self.resends
            && self.resends_after_unclear > 0
        {
            return Err("a write kind that can't be read back was resent after Unclear".into());
        }
        if self.resends && matches!(self.state, State::Reading { .. }) {
            return Err("a write that settles by resending read back".into());
        }
        match (&self.request.kind, &self.state) {
            (Kind::Read, State::Unclear { .. } | State::Reading { .. } | State::Intending { .. }) => {
                return Err(format!("a Read in {:?}", self.state));
            }
            (Kind::Write(_), State::Reading { deadline, fence }) => match fence {
                Some(fence) if deadline <= fence => {}
                Some(_) | None => return Err(format!("a Write's read-back past its fence {fence:?}")),
            },
            (Kind::Write(_), State::Sent { deadline, fence }) => {
                if !self.intent {
                    return Err("a Write sent with no intent appended".into());
                }
                match fence {
                    Some(fence) if deadline <= fence => {}
                    Some(_) | None => return Err(format!("a Write sent past its fence {fence:?}")),
                }
            }
            (Kind::Read | Kind::Write(_), _) => {}
        }
        if let (Some(floor), Some(sent), State::Sent { .. }) = (self.resend_floor, self.last_sent, &self.state)
            && sent < floor
        {
            return Err("a lagging Write resent inside its settle window".into());
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "call_tests.rs"]
mod tests;
