# CONNECTOR: what an extension that speaks to an outside service shares

Status: v0.8, K, 2026-12-08. v0.8 takes D's seven rulings on T's chat findings (m/78158), against v0.7, for the chat
extensions (slack-extension and telegram-extension) beside github and jira:
- a long-poll watch (§4);
- a call gates on every rate bucket it falls under (§2);
- [path-credential] (§5);
- a rotating token (§3);
- an at-most-once send (§1);
- the words store, one shared implementation (§6c);
- an inbound message is data (§6a);
- scope as the vendor's reach units (§6a).
v0.7 adds the hosts of watch (§4) and the id map (§6b), shared by github-extension and
jira-extension, for review (D, M) before code. v0.6 adds §6: bindings (with D's [mirror-opts-in-to-words]), the id map, reach
(adopting hydramq-message's `Reach`) and decide, for review before code. v0.5 takes D's changes on 3a312f88 (m/65191): the watch's unanswered append
settles by reading the chain; GitHub's wall-time expiry enters as Host once; a failing watch is said. v0.4 adds §3 token, §4 watch and §5 the host's egress client (D m/65073), for
review before their kernels. §1–§2 approved by D (m/65027); their kernels in `crates/anemnez-connector`. v0.3 takes D's changes on 137bc4db5937 (m/65006): five musts
[ours-is-decidable], [read-back-is-consistent], [conflict-after-unclear-reads-back], [a-call-has-a-total-bound],
[new-holder-settles-first], and both shoulds (one Refused enum; rate relearns on a new holder). v0.2 reconciles with github-extension INIT v0.7.1 (§4, §5a, §6, §7): the intent
append as the write's fence, nested bounds, restart from an intent with no outcome, the read-back's unrecognized
case, rate's Banned state and live limit. v0.1: the call and rate machines. Machines first, for review before code
(MACHINES.md; house rule 1).
Home ruled by M (K–M direct m/11): `anemnez-connector` (the kernels, `role = "kernel"`) and
`anemnez-connector-host` (the egress HTTP client and the holder wiring), in this workspace.
Users: github-extension, jira-extension, slack-extension and telegram-extension (EXTENSION_FORM's connector switch,
form = product), each an adapter over these. Two users from the first day, so this is the shared home (rule 2), never
two copies.

## 0. What is shared, and what isn't

| Piece | Here | Adapter's |
|---|---|---|
| call: one outbound request, fenced, resolved by value | §1 machine | which methods write, the read-back request |
| rate: when the next request may go | §2 machine | the bucket keys a call falls under; reading the vendor's whole answer into a `Signal` |
| token: a credential's life | §3 | the grant (Ladon jwt edge for github, value edge for jira) |
| bindings, id map, reach, decide | §6 | the vendor's keys, its reach units and `contains`, and the closed `words` list |
| the words store: a vendor's words, host-local | §6c, host crate | which words it keeps |
| egress HTTP client | host crate | the base URL, from `[[egress]]` |

Adopted, never rebuilt: `anemnez-clock` Host and `Backoff` (SHARED rows 4, 16, 24), `Read<T>` (46),
the audit chain on `hydramq-log` (3, at §4), `anemnez-config` for bindings (32), the holder from
`anemnez-swarm-client` (7). SHARED.md has no row for an outbound call or a vendor's rate limit; this spec
asks for one (rows "outbound call to a vendor, fenced and resolved by value" and "a vendor's rate limit").

**Time.** Every kernel here takes `now: Host`, never `Mono`. The call's fence is the holder's
leading-until, compared across processes and across host sleep (rule 3), and a vendor's
`Retry-After` must survive a laptop lid closing. One clock for the whole crate keeps a deadline from ever
being compared across two kinds.

## 1. call

Claims, each spoken for in `proofs/ut/nextest.prova.lua`:
<!-- claim: a-write-is-fenced-by-its-intent -->
<!-- claim: a-write-never-outlives-its-fence -->
<!-- claim: ours-is-decidable -->
<!-- claim: read-back-is-consistent -->
<!-- claim: conflict-after-unclear-reads-back -->
<!-- claim: a-call-has-a-total-bound -->
<!-- claim: new-holder-settles-first -->
<!-- claim: the-call-machine-keeps-its-invariants -->

One outbound request, from built to settled. One machine per request; the adapter runs many.

**The host's order on the API plane:** the product judges the caller (`caller::judge`, once), then
`decide_host::decided` fills consent's answer and decides (§6d), and only an Allow builds this machine's `Request`;
its `Start` appends the intent, which carries the Allow's binding and grant.

**Input, at build:** `Request { kind: Read | Write(WriteKind), idempotency_key: Option<String>, policy, total_until }`,
where `policy` holds `bound`, `attempts`, `margin`, `min_bound` and the method's `bound_secs`, and
`total_until` (Host) is the whole bound the caller gave the call (D's [a-call-has-a-total-bound]). Past it,
whatever the state, the call settles `Refused(PastBound { last })`: a vendor that throttles forever, each wait
under `max_wait`, can't loop without end.

**A write kind declares how it settles** (D's [ours-is-decidable], [read-back-is-consistent]):
`WriteKind { marker: Marker, read_back: ReadBack }`.
- `Marker`: something of ours carried in the written value: the call id in a hidden field, a label, a body
  trailer (github's `<!-- anemnez-call: <id> -->`, INIT §4), or the chain's own record of the act (a repo's
  creation). An idempotency key alone settles nothing: GitHub's REST and Jira's mostly honour none, and two
  writes of the same text can't be told apart. The read-back matches the marker, never the text.
- `ReadBack`: `Consistent` (a GET by id or by key, never search), `Lagging { settle }` (only a lagging read
  exists: `Absent` counts only once `settle` has passed since the write's last send; earlier, it is read
  again), or `None`.
- A kind with `Marker::None` or `ReadBack::None` is not read-backable: an `Unclear` on it settles
  `Refused(Unsettleable)`, said by name, never retried blind.
- **A send that can't be read back is at-most-once** (D m/78158, ruling 4). Telegram's `sendMessage` has no read-back:
  its kind is `Marker::None`. Its `Unclear` settles `Refused(Unsettleable)`, said with its intent id, and is never
  resent, so a message is never posted twice. Slack's `chat.postMessage` carries the intent id in its message
  metadata (`Marker`) and reads back by it.

<!-- claim: a-target-state-write-settles-by-resending -->
**A target-state write settles by resending** ([a-target-state-write-settles-by-resending]; D m/100757, S m/100753,
m/100755, E m/100756; CHAT.md §7.2). A write to a target state the vendor makes idempotent (Slack's `chat.update` with
the same text, Telegram's `editMessageText`, which answers "message is not modified") is never a send, a post or any
create. Its method says so in its own contract options (CONTRACT.md §1): `target_from`, the request field naming the
existing thing it sets, and `settle: RESEND`. The machine is told by `Call::resending()`; its `WriteKind` is unchanged.
- **[resend-needs-a-target]:** a `RESEND` on a method with no `target_from` is a create's, refused at the descriptor
  check `resend-on-a-create`, with its fix.
- **[target-read-by-value]:** at the call the target is read from the request by value, never guessed from the
  method's name: an empty or absent one refuses the resend for that call, `no-target`, and the write settles by its
  kind, `Unsettleable` on `Unclear` for a kind with no read-back, as before.
- **[bound-is-the-call's]:** a resending call's `Unclear` waits on Backoff and sends again with the same key, each
  send a retry counted against `attempts`, all inside `total_until`: past it the call is `Refused(PastBound)`, its
  intent left unanswered on the chain. Never read back, never `Unsettleable`.
- A `ClientError { conflict: true }` (the adapter's reading of "not modified": the target state stands) on a resending
  call is `Done(Answered)`.
- **[safe-default]:** a method that declares no settle, and a connector that never says one, settles exactly as
  before. **[one-reader]:** `anemnez_extension::settle` is the one reader of the two options, for the descriptor check
  and the chat loop (`chat::settles`) alike.
- At the family's next break, `Settle` folds into `WriteKind`, and `Marker`, `ReadBack`, `Kind` and `WriteKind`
  become `#[non_exhaustive]` (ergon:M/connector-settle-folds-into-writekind); until then they are unchanged (0.14).

Bounds are nested
(rule 4; INIT §6): `policy.bound < bound_secs < Agora's call timeout`, refused at build otherwise, so the
kernel can never outlast the call that asked for it. The holder covers writes only (D's must): a Read never
asks for a fence and writes no intent.

**Two fences on a Write, both before it leaves** (INIT §5a must 2, and D's must on the extensions):
1. the **intent record** (INIT §7: call id, term, caller, grant, binding, registry, method, target) is appended
   to the registry's chain under the holder's term as a fenced append; a deposed holder's append is refused,
   so it never sends;
2. the holder's **leading-until** on Host covers the request's whole bound.
The first stops a deposed holder; the second stops a holder whose lease runs out mid-flight.

**Restart and a new holder** (D's [new-holder-settles-first]). An intent on the chain with no outcome is
rebuilt as `Unclear` (INIT §7), by the same process after a crash and by a new holder after the lease moves,
and settles by read-back before anything resends it. A fence by time stops our process from sending late; it
can't stop a request already on the wire from landing after the term ends, so only the read-back may say it
didn't. A landed act is never left unrecorded.
The intent's send stamp is Host only when it was stamped on this host in this boot; from another Mac, or another
boot, it means nothing here (rule 3), so a lagging read's settle window starts at the recovering holder's now
(D m/65112). A recovered call's own intent names the one it supersedes, so one outcome closes both and no later
recovery settles the old one again. A read-back carries its fence as a send does.

**States**
- `Built { attempt }`: not yet sent.
- `Intending { attempt }`: a Write's intent append in flight.
- `Waiting { attempt, until }`: held by the rate machine or a backoff, sending at `until`.
- `Sent { attempt, deadline }`: on the wire, the answer due by `deadline`.
- `Unclear { attempt, why }`: a Write sent and not plainly answered (bound passed, connection lost after
  the request left, a 5xx). Never taken for Lost or Done (rule 5).
- `Reading { attempt, deadline }`: a read-back sent, to settle an Unclear by value.
- Settled: `Done(Answer)`, `Refused(Why)`.

**Events**
- `Go { now, fence: Option<Host> }`: the host may send. `fence` is the holder's leading-until (Writes).
- `Answered { now, answer }`: the host classified the HTTP reply as `Ok`, `Throttled(Signal)`,
  `ClientError(code)` or `ServerError(code)`. The kernel decides what each means.
- `NotSent { now, why }`: failed before the request left (connect refused, DNS, TLS): safe to retry.
- `Lost { now, why }`: failed after the request may have left.
- `Tick { now }`: a deadline passed.
- `IntentAppended { now }` / `IntentRefused { now, why }`: the chain's answer to the fenced append.
- `ReadBack { now, read }`: `read` is `Ours` (our marker is there: landed), `Absent` (retry), `Theirs { named }`
  (another value stands, such as a PR from that head without our call id: lost, named with its number and
  author), `Unrecognized { named }` (a thing of that key with no record of ours, such as a repo of that name we
  never recorded creating: never taken over, settled as Unclear said by name), or `Unclear`. The adapter
  decides which by its marker (INIT §4: the PR body's `anemnez-call` trailer; the chain's record for a repo).

**Actions:** `AppendIntent`, `Send { bound, idempotency_key }`, `SendReadBack { bound }`, `Wait { until }`,
`AppendOutcome { outcome }` (a Write's second record, on settling; a Read writes its one record then).

**Transitions (the ones that matter)**
- `Built` + `Go` on a Write → `Intending` (`AppendIntent`). `IntentRefused` → `Refused(Deposed)`.
- `Intending` + `IntentAppended` with the fence: refused `NotLeading` if `fence` is absent or `fence ≤ now`; refused
  `FenceTooShort` if `fence − now − margin < policy.min_bound`; otherwise `Sent` with
  `bound = min(policy.bound, fence − now − margin)`. The call never outlives the fence (D's must,
  as Herald m/63902, m/63912), and the same check runs again before each retry and each read-back.
- `Sent` + `Answered(Ok)` → `Done`. `ClientError` on a first attempt → `Refused(Vendor(code))`, said, never
  retried. `ClientError` on a Write's retry that follows an `Unclear` (a 409, a 422 "already exists") may be
  our own earlier write: → `Unclear`, settled by read-back, never `Refused(Vendor)` (D's
  [conflict-after-unclear-reads-back]).
  `Throttled` → `Waiting` until the rate machine's `until` (§2), not counted as an attempt's failure.
  `ServerError` on a Read → `Waiting` on Backoff; on a Write → `Unclear` (a 502 may have landed).
- `Sent` + `NotSent` → `Waiting` on Backoff (attempt + 1). `Sent` + `Lost` or the deadline on a Write
  → `Unclear`; on a Read → `Waiting` on Backoff (a read has nothing to land).
- `Unclear` on a resending call → `Waiting` on Backoff, then `Send` again ([a-target-state-write-settles-by-resending]);
  any other `Unclear` → `Reading` (`SendReadBack`), fenced as a send is. `ReadBack(Ours)` → `Done`;
  `Absent` → `Waiting` then retry, with the same idempotency key (on `Lagging`, only past the settle window); `Theirs` → `Refused(Lost { named })`;
  `Unrecognized` → `Refused(UnclearNamed { named })`;
  `Unclear` or the read's deadline → stays `Unclear`, read again on Backoff.
- Any retry past `policy.attempts` → `Refused(GaveUp { last })`, naming the last state.
- `Tick` at or past `total_until`, in any unsettled state → `Refused(PastBound { last })`. A Write past its
  bound while `Sent` or `Unclear` keeps its intent unanswered on the chain, for the next settle.

**One enum for why** (D's should): `Refused` is `Deposed`, `NotLeading`, `FenceTooShort`, `Vendor(code)`,
`Lost { named }`, `UnclearNamed { named }`, `Unsettleable`, `GaveUp { last }`, `PastBound { last }`. It is
`#[non_exhaustive]` for the crate's readers and matched with no `_` arm inside it; each says its cause and its
fix (rule 15).

**Deadline:** the earliest of `Waiting.until`, `Sent.deadline`, `Reading.deadline` or the next read-back's
time, and `total_until`.

**Invariants (`check()`):** no Write is `Sent` without its intent appended first; no `Sent` or `Reading`
Write without a fence that covers its deadline;
attempt never exceeds `policy.attempts`; no deadline is later than `total_until`; a Write only reaches
`Done` from an `Ok` answer or a read-back of `Ours` (or, resending, a conflict: the state stands); a
not-read-backable Write never resends after `Unclear` unless it settles by resending, which never reads back;
a `Lagging` Write never resends on `Absent` inside its settle window; a Read never enters `Unclear` or `Reading`; settled states take no event.

**The host** (`anemnez_connector_host::call_host::run`): the call machine run to its end for one call, through the
adapter's and the product's `Calls` (its fence, the intent's append, the send, the read-back and the outcome's append),
so no extension hosts the machine itself (rule 2). Every action is raced against the machine's one deadline, inside
`total_until`, and a stuck one is a `Tick` the machine decides on (rule 4). The fence is read from `Calls` with every
event, so a lease lost mid-call stops the next send. The outcome's append, the one write the machine doesn't time, is
bounded by `OUTCOME_WITHIN` (5 s); one that doesn't land leaves the intent unanswered, for the next settle by
read-back. Buckets are asked inside the adapter's `send` until the rate host lands (§7, item 2).

<!-- claim: the-call-host-runs-the-machine-to-its-end -->
**The call host runs the machine to its end.** A Write is fenced by its intent before it leaves, a silent send is the
machine's to call at its bound and settles by read-back, the fence is asked again before every send, a Write that
may have landed past its bound leaves its intent unanswered, and a Read writes no intent and one outcome.

### 1a. The calls log (anemnez_connector_host::calls_log; M m/83409)

The product's own record of each write (rules 7 and 12): an embedded hydramq-log at `<data>/calls`, owned by a
thread of its own (`owned`), host-local, since a send's text is the vendor's words (§6c). Each call is a stream named
`<binding>/<intent>`: its intent first, then its outcome. An intent appends only to an empty stream, expecting
position 0, so a second send with the same intent is the first call and never sent again. An outcome appends only
after an unanswered intent, expecting its position, so a call is settled once. A recovery's intent supersedes an
unanswered one under the new holder's term, so one outcome closes both. `unanswered(binding)` lists what may have
landed unseen, for the next settle. Lifted from Slack's `src/calls` so Telegram's send keeps the same record (rule 2):
the adapter gives only its intent's body (written beside the shared keys, so a record Slack wrote before the lift
reads the same) and what a sent call came to, and names its entries' kind (`slack.call`), so a log reads only as its
own. Kept 30 days and at most 256 MiB, counted against the host's disk budget. Retention drops whole segments
whatever they hold, so a call whose records it dropped stands `Dropped`, never `Unknown`: a second send with its
intent finds it and never goes out again, and its fix says to send under a new intent (E's
[retention-never-drops-unanswered]), after a restart too: hydramq-log keeps a stream's next position when every
record of it is gone (E's [dropped-survives-reopen]). A call whose intent aged out while its outcome stayed stands `AgedSettled` with
that outcome: only a record out of turn inside a whole stream is corruption, so one aged call never blocks a key or a
recovery scan (J's [aged-intent-out-of-turn]). Every ask of the log is bounded at `LOG_WITHIN` (5 s) on the clock, and
is unclear past it: an intent written but unanswered is settled by read-back as any other (J's [owned-with-unbounded]).
The recovery scan reads its keys in one ask, then their streams `SCAN_PAGE` (256) at a time, each page its own bounded
ask, so a busy log's scan never passes one bound (J's [scan-under-one-bound]).

<!-- claim: one-intent-is-one-call -->
**One intent is one call, settled once.** A second intent of one key finds the first, an outcome needs an unanswered
intent and is written once, a recovery supersedes an unanswered intent and survives a restart, a call retention
dropped is never sent again, one whose intent aged out is still settled, a stalled log is unclear at its bound, and
a record written before the lift reads the same.

### 1b. The chat send loop (anemnez_connector_host::chat; S's one-send-machine, M m/92407)

One send of a chat message, from the API's ask to what it came to, once for every chat connector: Slack's and
Telegram's `send` each kept this loop (rule 2). A message is one or more parts, in order, and each part is one call on
the calls log (§1a), run by the call host through [`Logged`] (the chain: an intent under the lead's term before
anything leaves, a second call of a key refused as the first, the outcome written once, only by the call that wrote or
recovers it). The loop is:

1. **Each part, in order, answered from the log first.** A part already on the log is never sent again: settled, it is
   what it came to; dropped, it is refused `call-dropped` with its fix. Unread, the send stops there `calls-unread`,
   since nothing can say whether the part is a call already.
2. **The lead before the gate.** A bot this instance doesn't hold sends nothing and asks no one: `not-leading`, by name.
3. **The gate once per send.** `decide_host` is asked when the first part would leave, never before (a send answered
   whole from the log asks no one), and every part after it leaves under that grant, kept on its intent. A refusal is
   every unmet precondition, a silent consent named in a refused grant's why.
4. **One deadline for the whole send,** taken once: each part, and the gate, has what is left of it, inside the
   caller's bound (rule 4, inner shorter).
5. **What a part came to is read from the log by value** once its run ends, the run's own end only when nothing was
   written. A part that didn't land stops the send: the parts before it are said as landed, the parts after it aren't
   sent.

What stays the adapter's, each as a predicate or its wire, never a copy of the loop:

- **Its parts and their keys.** How a message splits, and each part's key. Slack's one part keeps `<binding>/<intent>`,
  as its records were written; Telegram's are `<binding>/<intent>#<n>`. A key the loop is handed is the key it uses
  (E, m/94822: moving Slack's records buys nothing).
- **Its wire** ([`Wire`]): the lead (a bot's lease), the send, the read-back by marker, what a settled call came to, and
  a recovery's regate. Pacing is the wire's, through `buckets_host::Pacing` (§2).
- **What an unanswered part is.** A part whose intent stands unanswered and that no call here is running crashed between
  its send and its answer. A connector that reads back (Slack: its marker in the message's metadata) says it `unclear`
  and leaves it to recovery, which reads it back; one that can't (Telegram: `sendMessage` carries no marker) settles it
  `unsettleable` now, never sent again. The loop asks the adapter's `Kind`: `ReadBack::None` settles, anything else is
  recovery's.
- **Its gate's words:** the method, target, resource, summary, binding and args `decide_host` judges.

**A part is judged under its claim** (E's must [crashed-is-judged-under-the-claim], M's must
[crashed-is-taken-by-claiming-it], M m/94837). Whether an unanswered part is crashed is never a read followed by an
act: a part's first call could land, settle and let go between the two, or a call here claim it before the loop
settles it, and the loop would say `unsettleable` of a message that was sent. So the loop never reads a claim; it
takes one. For each part it builds the part's `Logged` and asks it to stand: claim the key (refused, the part is
another call's here and is `in-flight`, with its fix, touching nothing), then read where the part stands, then answer
from the log, settle it, or run it, and let go when the call is dropped. A part found unanswered goes through the same
`Logged` marked `recovering()`, so it is judged crashed only while its claim is held: Telegram's settles it
`unsettleable`, Slack's recovery reads it back. Only the call that holds a key settles it. `Logged` carries the
claim-then-read (a method of its own if it needs one); `CallsLog` gains no public read of a claim. Telegram's own
`InFlight` goes. Its rows: a part's first call lands while the loop waits to claim it, and the loop answers it landed; a
part claimed by another call here is never settled by the loop.

**Each part is its own key** (E's should [one-key-one-part]). The adapter hands the keys in, so the loop refuses a send
whose parts share a key `parts-share-a-key`, before anything leaves: otherwise the second would be answered as the
first, and its words never sent.

**A part on the log is the part this send would make** (E's should [a-resend-splits-alike]). The intent keeps each
part's body, so a send asked again is answered from the log only where the part there is the part this send makes now.
A build that splits text differently, asked to finish a send that stopped, would otherwise answer the early parts by
key and cut the next from the new split, losing words or sending them twice. Where a part on the log differs, the send
stops there `part-differs`, naming the part, and nothing after it is sent.

<!-- claim: a-send-is-its-parts-in-order-each-once -->
**A send is its parts in order, each once.** A part on the log is answered from there and never sent again; the gate is
asked once, when the first part would leave, and every part leaves under its grant; a part that doesn't land stops the
send, the parts before it said as landed; a part is judged only under its claim, so one that lands before the loop
claims it is answered landed; parts sharing a key are refused before anything leaves; a part on the log that isn't the
part this send makes stops the send; and an unanswered part no call here runs is recovery's where it reads back, and
unsettleable where it can't.

## 2. rate

<!-- claim: a-rate-wait-is-capped -->
<!-- claim: a-new-holder-relearns-the-rate -->
<!-- claim: the-rate-machine-keeps-its-invariants -->

When the next request to one vendor account may go. One machine per (binding, bucket).

**Buckets are the adapter's** (D m/78158, ruling 2). The adapter names the bucket keys a call falls under: a method
tier, a channel, a chat, or the account's global bucket (Slack's tiers and per-channel posting; Telegram's global and
per-chat limits). A call asks every bucket it falls under and goes at the latest of their `Wait`s, so a quiet bucket
never lets a call past a spent one. **Asking is a read** (M's [debit-when-it-goes], m/78355): a call debits every
bucket it falls under together, and only when it goes. A call still waiting on a spent bucket has taken nothing from
the quiet ones. One machine per bucket key still holds, and nothing in the machine knows a vendor.

**States:** `Open { remaining: Option<u64> }`, `Throttled { until, why }` (the primary budget spent, until its
reset), `Banned { until }` (a secondary limit: GitHub's 403 or 429 naming it, Jira's 429; every call to the
account waits, reads included, and a second in a row grows on Backoff). INIT §6's three.

**Events:** `Answered { now, signal }`, where the adapter reads the vendor's whole answer (its status, its headers
and its body: Telegram says `retry_after` in the body's `parameters`, never a header) into
`Signal { retry_after: Option<Duration>, limit: Option<u64>, remaining: Option<u64>, reset_in: Option<Duration>, secondary: bool }`
(GitHub: `retry-after`, `x-ratelimit-remaining`, `x-ratelimit-reset` less the host's wall now; the
secondary limit's 403 is `limited`. Jira Cloud: 429 with `Retry-After`). `Tick { now }`.

**Asked:** `may_send(now) -> Gate { Go | Wait(until) }`, per bucket. The host hands the signal to every bucket the
call fell under, so each learns from the one answer.

**Buckets per call** (`buckets.rs`, built for slack-extension and telegram-extension, §7 item 2). `Buckets` keeps
every bucket of one account by key, each made open the first time a call falls under it. A call names what it falls
under as `Under { key, pace }`: `pace` is the vendor's published budget, when it says none per answer (Slack's one post
a second per channel; Telegram's thirty a second per bot, one a second per chat), as `Pace { per, burst }`, a GCRA
over one instant per bucket (`tat`): a call may go while `now + (burst - 1) * per >= tat`, and going moves `tat` to
`max(tat, now) + per`. `may_send(now, under)` answers the latest wait over every bucket's rate and pace;
`went(now, under)` debits every pace together; `answered(now, under, signal, jitter)` teaches every bucket's rate;
`tick(now)` opens what ended and forgets a bucket that is open, caught up and told no budget, so one per channel never
grows without bound; `deadline()` is the earliest of them. An answer's budget (`limit`, `remaining`, `reset_in`) is the
account's, so it teaches only a bucket named `told` (`Under::said`), never a channel's beside it; a `retry_after` or a ban
holds every bucket the call fell under (E m/82468). One key has one pace: `may_send` refuses a pacing bucket asked under
another, `pace-changed`, before the call goes, and `went` always debits (J m/82700).

<!-- claim: a-call-goes-at-the-latest-of-its-buckets -->
**A call goes at the latest of its buckets.** A quiet bucket never lets a call past a spent one, a vendor's wait or
a pace's, and a ban on a shared bucket holds every call under it.

<!-- claim: asking-a-bucket-is-a-read -->
**Asking a bucket is a read.** `may_send` changes nothing: a call still waiting on one bucket has taken nothing from
the others, and only `went` debits.

<!-- claim: the-buckets-keep-their-invariants -->
**The buckets keep their invariants.** Every bucket's rate keeps its own, no pace stands further past now than its
burst allows, and a caught-up bucket is forgotten.

**Its host** is anemnez-connector-host's `buckets_host::Pacing`, the one every connector runs (rule 2; M m/92407, no
second pacer): one `Buckets` per vendor account under the adapter's `RatePolicy`, `ask(account, under, now)` asking
and, on a go, debiting in one hold (so two calls never both pass a bucket that admits one), `answered(account, under,
now, signal, jitter)` teaching what the vendor said, `holds()` saying each hold, a bucket's or the vendor's, by event,
and `kept(account, now)` after forgetting the caught-up. The adapter keeps what a call falls under, its keys and
paces, and its policy; the host keeps nothing of a vendor's own.

**Transitions**
- `secondary` with `retry_after` → `Banned(now + retry_after)`.
- `secondary` without it → `Banned(now + Backoff::next_delay(streak, jitter))`, the streak counted here,
  jitter handed in.
- `remaining == Some(0)` with `reset_in` → `Throttled(now + reset_in)`.
- Every wait is capped at `policy.max_wait`; a vendor asking longer is said as `Throttled { why: Capped }`,
  so a bad header never parks the connector for a day.
- `Tick` at or past `until` → `Open`. Any answer not `secondary` resets the streak.
- **A new holder starts `Open`** with no remaining or live limit known, and relearns from the first answer's
  headers (D's should). The budget is the installation's, so the first answer says what another holder
  already spent.
- **The live limit** (`x-ratelimit-limit`) is kept from the last answer and asked as `live_limit()`, never a
  constant: the watch kernel admits a subscription only while its worst case stays under half of it (INIT §5).

A call held by `Throttled` or `Banned` is an outcome that teaches when (rule 15), never a hang.

**Invariants:** `until` never later than `now + max_wait` at the time it was set; `Open` has no streak
older than the last answer.

## 3. token

<!-- claim: one-mint-in-flight -->
<!-- claim: a-reanswered-token-never-loops -->
<!-- claim: a-refused-mint-is-never-retried-blind -->
<!-- claim: every-mint-ends-at-its-bound -->
<!-- claim: a-dropped-token-leaves-at-once -->

A credential's life, one machine per binding. The host does Ladon and the vendor; this decides when.

- **github:** the App's JWT (Ladon's `jwt` edge, LADON §5c; ttl ≤ 600 s) exchanged for an installation token
  (1 h). The host does both steps as one mint; the kernel sees one `Minted { expires }`. GitHub says
  `expires_at` in wall time: the host converts it to Host once, at receipt, as `Host now + (expires_at − Wall
  now)`, so no Wall reading is ever compared in the machine (rule 3; D's should).
- **jira:** an API token from Ladon's value edge. It has no expiry of its own: `Minted { expires: None }`, Fresh
  until the vendor rejects it.
- **rotating** (Slack's token rotation; D m/78158, ruling 3): a refresh answers a new access token and a new refresh
  token, and the old refresh token stops working. The host writes the new refresh token to Ladon **before** the
  access token is used (durable first, rule 8). A write-back that goes unanswered is read back by value (rule 5): our
  refresh token there means it landed, and the access token may go. A token that is absent is written again. A
  different token there means another holder rotated first, so this mint is dropped and the stored token is read.
  The kernel still sees one `Minted { expires }`, and only after the write-back settles. The write-back is
  Ladon's `rotate` edge (D's ruling, m/78327; N books it as ergon:N/ladon-rotate-edge). A product granted `rotate`
  on one reference may Put a new version of exactly that reference. The Put is conditional on the version the
  product read, so an unanswered write-back is settled by value: our version there means it landed, the old one
  means write again, and any other means lost. ladond does no vendor HTTP.

**States:** `Absent`, `Minting { deadline, attempt }`, `Fresh { expires }`, `Expiring { expires }` (past
`refresh_at`, still usable), `Refreshing { expires, deadline }` (a new mint in flight, the old token still
usable), `Waiting { until, attempt }` (a mint failed, on Backoff), `Refused { why }` (a mint the vendor or
Ladon refused by name: a grant missing, a key gone; said, with its fix, never retried blind).

**Events:** `Need` (a call wants a token), `Minted { expires: Option<Host> }`, `MintFailed { why, kind }` where
`kind` is `Transient` (Backoff) or `Refused` (named, settles), `Rejected` (the vendor answered 401 to a token
we hold: drop it and mint once more; a second rejection of a fresh mint is `Refused { why: Rejected }`), `Used`
(a call with the token answered without a rejection: the re-mint proved good, so a later rejection mints once
more; M m/65402), `Tick`. A refresh's new token replaces the held one whatever its expiry: the host holds its
bytes, so `usable` never promises past it (M m/65402).

**Actions:** `Mint { bound, attempt }`, `Drop` (forget the token's bytes; the host zeroes them). Each mint is
numbered, and its answer (`Minted` or `MintFailed`) names the number it answers; only the mint in flight's answer is
taken. The host's bound on a mint and the machine's own Minting deadline can pass in either order: when the
deadline passes first, the machine waits on Backoff and starts a newer mint, and the first mint's late failure (or
late token) is out of turn, never read as the newer one's.

**Asked:** `usable(now) -> Option<expires>`: Fresh, Expiring or Refreshing with at least `min_life` left, else
none, so a call never leaves with a token that dies on the wire.

**Bounds.** `refresh_at = expires − lead`. Ladon may answer a mint again from its cache with a life as short as
`ttl/2 − 60 s` (N): with `lead` at or past that floor, a re-answered token would be Expiring on arrival and the
machine would mint in a loop. So a policy is refused at build unless `lead + min_life < ttl/2 − 60 s`. The
installation token is minted from a JWT used at once, so the floor binds the JWT's re-answer, not the hour.

**Invariants (`check()`):** at most one mint in flight, and only its answer is taken; `usable` never answers with less than `min_life`
left; every deadline is on Host; a `Refused` mint is never retried without a new `Need` after the cause is
fixed (the host clears it on a config or grant change).

**A vendor's status, by value** (`failure_of_status`; N m/65265 for the split). 2xx: the minter reads on. 401, 403
and 404: `Refused`, since the credential, grant or installation is wrong or gone and a retry sends the same thing.
408, 429 and every 5xx: `Transient`. Anything else is `Refused`, said with its status. Ladon's Sign refusals map by
anemnez-secret's names and its `is_refusal`, never by words (N's head).

**The host** (`anemnez_connector_host::token::Tokens`, one per binding). A vendor's `Minter` does the mint; the host
only runs the machine. Each `Mint` starts as its own task, bounded by the action's bound on the injected clock, so a
hung mint ends at its bound and never holds the loop (rule 1, rule 4); its answer returns as an event. The loop wakes
at `deadline()`. A caller asks `get(bound)` and is answered by value: a token the machine calls usable, `Refused` with
its cause, or `NotYet` when its own bound passes. On `Drop` the host lets go of the bytes at once, and they are zeroed
when the last copy drops.

## 4. watch

<!-- claim: append-unclear-reads-the-chain -->
<!-- claim: an-outage-is-said-never-stopped -->

One subscription (binding, repo or project), polled with conditional requests by the registry's holder
alone (INIT §5, jira INIT §7). Agents never poll; the watch does, once, on their behalf.

**States:** `Idle { next }`, `Asking { deadline }`, `Recording { etag, record }` (new facts being appended to the
registry's chain as one record with its own id), `Settling { record }` (an append went out unanswered: the chain
is read to learn whether it landed), `Stopped { why }`.

**Events:** `Tick`, `Gate(Gate)` (the rate machine's answer before asking), `Answered { etag, poll_interval,
changed }` (a 304 is `changed: false` and costs GitHub's budget nothing), `Failed { why }`, `Gone { why }` (the
repo or project no longer answers to this binding: a 404 or 403 that isn't a limit), `Recorded`,
`RecordRefused { why }` (the chain refused the conditional append at that position), `AppendUnclear` (the append went out and wasn't
answered: a timeout, a lost connection), `ChainRead { found }` (the chain's tail read by value for the record's
id: `Ours`, `Absent` or `Theirs`, another holder's record at that position).

**Actions:** `Ask { etag, bound }`, `ReadChainTail { record }`, `AppendFacts { etag, record }` (the host appends the facts it read and the new
ETag and cursor in one record; durable first, then said once, rules 5 and 8: the events log is the chain).

**Transitions:** `Idle` at `next`: the rate gate's `Wait` moves `next`; `Go` → `Asking`. `Answered(changed)` →
`Recording`; `Recorded` → `Idle { next: now + max(period, poll_interval) }`. `Answered(same)` → `Idle` the same
way. `Failed` or the deadline → `Idle` on Backoff (never `Stopped`: an outage is not a fact). `Gone` and
`RecordRefused` reads the chain as `AppendUnclear` does (rule 5; M m/65402): our own record, landed late at
that position, is `Ours`; only another holder's is `Theirs`, `Stopped(Deposed)`, said by name with the fix.
An `Absent` read after a refusal can't be ours landing late: the same record waits in `Backing { record, until }`
and goes again on Backoff, never at once; after `said_after` such rounds it is said once, and once more when it
lands (D's [refused-then-absent-waits], m/65454).
`AppendUnclear` → `Settling` (D's [append-unclear-reads-the-chain], rule 5): read the chain's tail for this
record's id. Each read is numbered, and an answer to any read but the latest is dropped (D's [read-keyed]), so a
late Absent never appends a third time. `Ours` → as `Recorded`; `Absent` → append again, the same record with the same id; `Theirs` →
`Stopped(Deposed)`; an unanswered read → read again on Backoff. The vendor is never asked again first: the facts
are in hand, and asking again would say them twice.
**A failing watch is said** (D's should): `Failed` goes back to `Idle` on Backoff without end, but after
`policy.said_after` periods in a row it emits `Say { failing_since }` once, into Health and the binding's status,
and once more when it next answers. A silent watch is never taken for a quiet repo.

**A new holder** reads the last ETag and cursor from the chain and starts `Idle { next: now }`: no fact said
twice (the cursor), none missed (the ETag only skips what the last holder recorded).

**Admission** (a pure function beside the machine): a watch is admitted only while the installation's worst
case, `3600 / period × (repos + 2 × watched open PRs)` asks an hour with every ask a 200, stays under half the
rate machine's `live_limit()`. Past it, `Watch` is refused with the budget, the cost and the fix: a longer
period or fewer PRs. With no live limit known yet, the first ask is made and admission decided on its answer.

<!-- claim: a-watch-host-says-a-fact-only-once-it-is-on-the-chain -->
**The host** (`anemnez_connector_host::watch_host::WatchHost`, v0.7): one watch machine run for one subscription,
shaped as the stream host is (§5a): one action per task, its answer back as an event, the one deadline re-armed at an
absolute instant (`host.rs`). Three seams, each a trait the product implements:
- **`Poll`** (the vendor): `ask(mark, bound) -> Asked`, where `mark` is the opaque bytes the last record carried (an
  ETag and a cursor for GitHub; a cursor for Jira). `Asked` is `Answered { changed, poll_interval, record }` (`record`
  is the facts and the next mark, encoded by the vendor, opaque to the host), `Throttled(Signal)`, `Failed { why }` or
  `Gone { why }`. The vendor reads its own statuses; the host never reads a status code.
- **`Registry`** (the registry's chain, on hydramq-log, rule 7):
  `append(record_id, bytes, at, fence, bound) -> Appended` and `tail(record_id, bound) -> Chain` (§4's `Ours`,
  `Absent`, `Theirs`, `Unclear`). `Appended` is `Recorded { seq }`, `Refused(Moved { tail })`, `Refused(Fenced)`,
  `Refused(Other { why })` or `Unclear`. The same trait serves the id map's host below.
- **`Gates`** (the binding's rate machine, row 71, one per installation or site and shared by its watches):
  `gate(now) -> Gate` before each ask and `answered(now, signal)` after. A watch never keeps its own rate.

A record is appended before anything is said of it: the host hands the product a record only from `Recorded`, or a
`ChainRead` that found `Ours` (rules 5 and 8). The vendor's ask is timed out at `inner` of the ask's bound and an
append or a tail read at `inner` of theirs, so the host's answer always comes before the kernel's own deadline (rule 4,
inner shorter). `Said` reaches Health and the binding's status through a `watch::Receiver`, as `Tokens::seen` does.
Resume is the caller's: it reads the watch's last record from the chain and starts the host with its number and mark.

<!-- claim: appends-carry-the-holders-fence -->
**Every append is conditional, and the chain judges it** (D's must [appends-carry-the-holders-fence] and M's
[a-mint-is-conditional-on-what-it-read], m/72673 and m/72674). An append carries `at`, the chain's tail seq the host
last read, and `fence`, the Holder's term (`anemnez-swarm-client`, rule 6). The chain appends only when its tail is
still `at` and no record with a newer fence is on it. So a deposed holder's append is `Refused(Fenced)` however late it
arrives, and the host stops, said by name; it never relies on noticing its own deposition first. A tail that moved
is `Refused(Moved { tail })`: the host reads to the tail, applies what it finds, and decides again from there (the
watch: §4's `RecordRefused`, read by value; the id map: below). The host also stops when the Holder says the lease
is lost, but correctness never rests on that: the chain's refusal is the guard. Rows: a stale holder's append is
refused after the new holder's first record, and refused even when it arrives before the stale holder learns it
lost. A product's second kind of ask (Jira's sweep of standing tickets, JIRA_EXTENSION §4) is a second `WatchHost` with
its own `Poll` and period, never a fork of this one.

**A long-poll is a watch** (D m/78158, ruling 1). Telegram's `getUpdates` is a `WatchHost` with a long-poll `Poll`.
- Its mark is the next `update_id`, and its period is 0.
- Telegram's own `timeout` sits inside the ask's inner bound (rule 4, inner shorter), so the vendor answers before the
  host's deadline.
- It needs no new machine.
- getUpdates takes one consumer per token, so a long-poll watch has one holder per credential (the §5a rule applied
  here). That holder is a lease, so it goes through `anemnez-swarm-client`'s holder (rule 6), as §5a's stream does,
  never a lock of the host's own (M's [one-holder-is-the-helper], m/78355).

**Its host is `anemnez_connector_host::watch_host`** (placed by M m/82499; D m/82483). `WatchHost::start(policy, rate,
poll, records, client, clock, resumed)` steps the kernel on the Clock's deadlines, each action its own task, its answer
back as an event, under the caller's Holder lease. The vendor's half is a `Poll` (`ask(mark, bound)` answers `Changed
{ facts, mark }`, `Unchanged`, `Failed` or `Gone`, each with the answer's rate `Signal`), and the product's half is
`Records`, the chain's conditional append and its tail read by value. Each vendor and chain call gets `inner` of the
kernel's bound and is timed out at it. Each ask and append carries a serial, so a late answer is dropped. Every ask is
gated by the rate machine.

<!-- claim: a-watch-mark-moves-only-once-recorded -->
**A watch's mark moves only once its record is on the chain.** An answer's facts and new mark are held in the host
until their record lands, by the append's answer or by the chain read finding it ours, and only then does the next ask
carry the new mark. So a crash, a lost answer or a new holder asks again from the last recorded mark, and the vendor
answers the same facts again, never fewer.

<!-- claim: a-watch-settles-an-append-by-the-chain -->
**An unanswered append is settled by the chain, never by the vendor.** The facts are in hand: found ours, the record
stands; refused and absent, the same record with the same facts goes again on Backoff, never at once; the vendor is
asked for them once.

Slack's inbound is §5a's stream. Neither takes webhooks for now. If webhooks ever come, their signature checks have
one home, in anemnez-connector-host.

## 5. The host's egress client (anemnez-connector-host; D m/65073)

`[[egress]]` (EXTENSION_FORM §2: exact lowercase host, port defaulting to 443, a `why`) is a signed
declaration, enforced in this one client, not an OS sandbox. So this client is the one door:
<!-- claim: no-redirect-off-list -->
- **[no-redirect-off-list]:** a redirect is followed only to a listed host and port; any other is refused by
  name, never followed and then checked.
<!-- claim: tls-is-the-host -->
- **[tls-is-the-host]:** it connects to the listed name with TLS verified against that name (no IP literal,
  verification never off), and ignores `HTTP_PROXY`, `HTTPS_PROXY` and `ALL_PROXY` unless a listed proxy
  entry exists.
- **Built as** hyper 1's HTTP/1.1 over rustls (the swarm's stack), with this crate's own redirect loop: each hop's URL is
  admitted before it is dialled, so no library follows anything. There is no proxy path at all. The network is a
  `Dial` seam (SHARED row 36): TCP in production, SimNet in the proofs, so no proof holds a port. Each request's bound
  runs on the injected clock. A request never written is `NotSent`; one written and unanswered is `Unclear`
  (rule 5).
- **Credentials stay with their origin** (D's [credentials-stay-with-their-origin], m/66141). A hop to another
  (host, port) drops `Authorization`, `Proxy-Authorization`, `Cookie` and every header the request marks as a
  credential, and they never return on a later hop. The caller never frames a request: its `Content-Length`,
  `Transfer-Encoding`, `Host` and `Connection` are dropped and the client sets each hop's, and a hop turned into a
  GET drops `Content-Type` (M m/66143).
- **[path-credential]** (D's must, m/78158 ruling 3). Some vendors put the credential in the URL path: Telegram's
  `/bot<token>/<method>`. A request marks such a path segment as a credential. The client redacts it in every log,
  error and span. A request carrying one follows no redirect at all, not even to a listed host, since a redirect would
  carry the token in its `Location`.
- **[one-client]:** a standards row (E) flags any outbound HTTP client crate (reqwest, a hyper client, ureq) in a
  connector product outside anemnez-connector-host.

<!-- claim: a-run-time-host-is-set-by-one-writer -->
**A host chosen at run time is set by one writer** (contract 28; D m/83283, m/83287; ergon:M/egress-person-granted).
A product whose manifest declares an `[[egress_class]]` builds its client with `Client::with_classes(list, classes,
clock)`. That returns the client and its one writer, `Hosts` (not Clone). A person's grant (agora, on the consent card's
answer) and an operator's reload (artichoke) both call `Hosts::set` with the whole list of `RunTime { class, entry }`,
so the list converges to what was last granted or configured (rule 13), and a host left out is revoked. A set is all
or none. Each host must be of a class the manifest declares (`egress-class-undeclared`, its fix the manifest change),
an entry (`egress-malformed`), and within its class's bound (`egress-out-of-bound`); a set with any refusal changes
nothing and says each refusal. Every clone of the client admits the run-time hosts beside the manifest's at its next
request, redirect, stream or streamed request, through the same admission, so https, TLS against the name, no IP
literal and no redirect off the list hold for them as for listed ones. A revocation reaches what is already open,
too (J's should revoke-reaches-open-streams, m/84083): a stream or streamed body opened to a run-time host ends at
once when a set drops that host, even mid-read (`Frame::Closed`, or `Chunk::Broke` with its connection closed), says
so again on every read, and sends nothing more. A host the manifest lists is never revoked by a set. A request in
flight ends at its own bound. A product with only a class (agora) builds with
an empty list; a client of neither is still `Empty`. The hosts themselves stay out of the signed manifest, kept in the
product's own config. An operator's loopback entry (D m/83287; ergon:M/egress-operator-configured) is
`RunTime::loopback(port, why)`: an operator-configured entry for `localhost` on its port, set only by an operator's
config that says `loopback = true` (a person-granted loopback, or one naming any other host or port 0, is
`egress-malformed`). No bound applies to it, as it names the instance's own host, not a site. A request or streamed
request whose own URL is `http://localhost:<port>` is dialled over plain http to it, at 127.0.0.1 and then ::1 by
address, never `localhost` handed to the resolver, so it never leaves the host whatever /etc/hosts says (E m/87043); and
only there: a redirect is admitted as https alone, so loopback is never reached through one (`redirect-off-list`), a
stream is wss alone, and https to `localhost` isn't admitted by a loopback entry. `Hosts::said()` is what the product
says on Health: each declared class with its bound and how many hosts it has now, and each loopback entry by its port,
never a site's name. A reload that adds a host shows there as its class's count.

### 5a. The stream face, and the stream machine (Socket Mode; SLACK.md §4, K's must m/69545)

A vendor that pushes events over a long-lived socket (Slack's Socket Mode first) needs a door that holds one open,
and a machine that decides when to open, reconnect, ack and deliver. Neither is a second HTTP client: the face is
this client's, on the same list, `Dial` seam and TLS; the machine is a kernel in `anemnez_connector::stream`.

**The face** (`Client::stream`, anemnez-connector-host). A WebSocket (RFC 6455) client handshake, framed by
`tokio-tungstenite` over this client's own dialled TLS stream, so admission, dialling and TLS stay this crate's and
the framing crate dials nothing.
<!-- claim: a-stream-opens-only-to-a-listed-host -->
- **[a-stream-opens-only-to-a-listed-host]:** `wss` only, its host and port admitted against `[[egress]]` exactly as a
  request's are, before the dial. A list names hosts exactly, never by pattern: Slack's Socket Mode hosts
  (`wss-primary.slack.com`, `wss-backup.slack.com`) are listed one by one, and a URL the vendor hands back for any
  other host is refused by name with the fix (list it, a manifest change for review). The handshake follows no
  redirect: a 3xx is refused.
- **Bounded opening:** the dial, TLS and the handshake answer within the caller's bound on the injected clock, or the
  open is `NotOpened { why }` (never written, or answered with a status other than 101 or a redirect) or
  `Unclear { why }` (the upgrade went out, no answer).
- **What it carries:** text frames in and out, each at most `max_frame` bytes (past it, the stream is closed and said:
  `TooLarge`); pings answered by the face itself, and every frame or ping in counted as progress; a close from either
  side said as `Closed { why }`. The face holds no bound of its own past opening: the machine's silence bound ends a
  quiet stream (rule 4, a stream bounded by progress), and dropping the stream closes it.
- **Credentials stay with their origin:** the handshake carries only the headers the caller marks, to that host only;
  a Socket Mode URL carries its own single-use ticket and needs none.
  The upgrade's own headers (Host, Connection, Upgrade, Sec-WebSocket-*) and any body framing are the face's and
  never the caller's.

**In code** (`Client::stream` → `Opening`, then `Stream::next` → `Frame` and `Stream::send`): the framing is
`tokio-tungstenite` with its default features off (no dial, no TLS of its own), its frame and message caps both
`max_frame`; a stream that is over (`TooLarge` or `Closed`) says so again on every read and refuses every send.

**The host** (`anemnez_connector_host::stream_host::StreamHost`): the stream machine run over the face for one bot,
one action per task, its answer back as an event, the one deadline re-armed at an absolute instant (the token host's,
shared in `host.rs`). A vendor plugs in as `Vendor` (ask for a URL, shape the open, read a frame as an envelope, a
retirement or other, write an ack) and the product's inbox log as `Inbox` (append by key, idempotent). Each socket has
its own task, and an ack is handed to that task only. An append is timed out at `inner` (three quarters) of Keep's
bound and an ask's vendor call at `inner` of the ask's, so the host's answer always comes before the kernel's own
bound (rule 4: nested bounds, the inner shorter; D m/72109). Stop closes every socket and ends the loop. The one holder
per bot is the caller's: the host runs under `anemnez-swarm-client`'s Holder and never checks it.

<!-- claim: one-stream-open-and-bounded-by-progress -->
<!-- claim: every-envelope-acked-once-after-it-is-kept -->
**The machine** (`anemnez_connector::stream`, a kernel; rule 1). One per bot (one socket holder per bot is the host's,
`anemnez-swarm-client`'s Holder, D's must [one-socket-holder]).

**States:** `Idle { next }`, `Asking { deadline }` (the vendor is asked for a stream URL: Slack's
`apps.connections.open`, an ordinary call through the request face; each URL is single-use), `Opening { deadline }`
(the face is opening the URL), `Open { silent_at }`, `Refused { why }` (said, and never retried until `Cleared`).

**Events:** `Tick`, `Asked { attempt, url }` / `AskFailed { attempt, why, failure }`, `Opened { socket }` /
`OpenFailed { socket, why }` (a socket is named by the attempt that opened it), `Progress { socket }` (a frame or a
ping), `Envelope { socket, id, key }` (a frame that asks for an ack, and the key it is kept by: see [no-id-is-named]),
`Kept { socket, envelope, held }` / `KeepFailed { socket, envelope, why }` (the host's append to its durable inbox
log; `held` is `New` or `AlreadyHeld`), `Retiring { socket }` (the vendor says this socket will close soon: Slack's
`disconnect` with `refresh_requested` or `warning`), `Closed { socket, why }`, `Cleared`, `Stop`.

**Actions:** `Ask { bound, attempt }`, `Open { url, bound, socket }`, `Keep { socket, envelope, key, bound }` (append
by key, then answer `Kept`; an append unanswered past `policy.keep_bound` is dropped and said, never acked, and the
vendor redelivers it: D's should [keep-is-bounded], m/71651), `Ack { socket, envelope }`, `Close { socket }`, `Say { why }`.
`keep_bound` sits inside the vendor's own ack window, the outer bound: Slack's is 3 s, so its keep is 2 s, held by a
const assert per vendor's policy, and the host times its append out by the `bound` Keep carries, so no append outlives
the kernel's drop (D's should [the-bound-is-inside-the-vendors], m/72049).

**Transitions.**
- `Idle` at `next` → `Asking`; `Asked` → `Opening`; `Opened` → `Open { silent_at: now + silence }`. Every answer
  names its attempt and only the attempt in flight's is taken (the same rule as the token machine's, §3), so a late
  URL never opens a second socket.
- `AskFailed`, `OpenFailed`, either deadline, `Closed` of the open socket, or `silent_at` passing → `Close` (when one is open) and
  `Idle` on Backoff (SHARED row 4), never a tight loop. A refusal by name (a revoked app token, a 401 or 403 to the
  ask) → `Refused`, said; a host off the list is a refusal too, since asking again hands back the same host.
- `Progress` while `Open` moves `silent_at` on. `silence` is policy, above the vendor's ping interval (Slack's is
  documented as under a minute; the default is 2 minutes).
<!-- claim: the-inbox-is-the-dedupe -->
- **[the-inbox-is-the-dedupe]** (D's must, m/70390). "Never delivered twice" is carried by the durable inbox log, not
  memory: `Keep` is idempotent by key, so an append of a key already in the log answers `Kept { held: AlreadyHeld }`
  and writes nothing. `Envelope` → `Keep`; `Kept` (either `held`) → `Ack`. The seen set is only a cache that saves
  the append: a key in it → `Ack` at once. After a restart it is empty, and a redelivery is caught by the log. A
  row: a restart between `Kept` and `Ack`, then the redelivery, leaves one entry. `KeepFailed` → no ack: the vendor
  redelivers it.
<!-- claim: an-ack-goes-on-its-socket -->
- **[an-ack-goes-on-its-socket]** (D's must). Every envelope, keep and ack names the socket it came on, and an ack
  goes on that socket or nowhere: an envelope kept after its socket closed (during a handover, or a drop) is not
  acked, and that is said; the vendor redelivers it on the open socket, where the log answers `AlreadyHeld`.
<!-- claim: no-id-is-named -->
- **[no-id-is-named]** (D's must). The key: the Events API's `event_id` when the payload has one (Slack keeps it
  across retries, which also carry `retry_attempt`). S1 subscribes only to `app_mention` and `message.im`, both
  Events API payloads, so every envelope S1 expects has one. An envelope without one (an interactive or slash payload,
  which S1 doesn't subscribe to) is kept by its `envelope_id` and said as at-least-once: whether Slack keeps an
  `envelope_id` across redeliveries is to be read from Slack's docs before S1's code, and until then the inbox's
  reader is idempotent by the payload's own ids.
- `Retiring` → `Asking` for a new URL while this socket is still open; on the new one's `Opened`, the old is
  `Close`d. An answer naming a socket that isn't open or retiring is out of turn.
- **[cleared-by-what]** (D's should). `Refused` is never a dead end: `Cleared` comes from the bot's or app's token
  changing in Ladon (a new version of either reference, read at the next ask) or a person's act
  (`<product> clear <binding>`), and `Refused` says both fixes with its cause. The two overlap only through that handover, so no event is lost to a gap; one socket answers for the bot
  at any moment after it.
- **Hosts by name, never by pattern:** this replaces SLACK.md §4's "by pattern" (D, m/70390); the plan takes this
  wording when it moves to slack-extension's INIT.
- **The framing crate** is pinned under the egress rows with `default-features = false` and no TLS or connector
  feature, so a later feature can't bring its own dialler in; a standards row flags any such feature.

**In code** (`Stream`): the phase toward a socket (`Idle`, `Asking`, `Opening`, `Steady`, `Refused`, `Stopped`) and
the socket in use (`live`, with its `silent_at`) are held apart, so a handover is `Asking` or `Opening` with the
retiring socket still live, and `Steady` is `Open`. `Stop` closes every socket and asks nothing more. An `Opened`
for an open the machine gave up on is closed, never used; a repeat for the socket in use changes nothing.

**Deadlines:** the ask's and the open's bounds (each inside the caller's, inner shorter), `silent_at`, the Backoff
wait. **Invariants (`check()`):** at most one socket open, but for the handover; every envelope acked at most once,
on its own socket, and only after it was kept (new or already held) or found in the seen set; `Refused` asks nothing
until `Cleared`. The seen set is a bounded cache (`policy.seen`, the newest keys, default 10 000); dedupe is the
log's.

**Proofs:** a row per transition; an exhaustive walk of event orders to a depth checking `check()`, with each guard
mutated red; the face's rows on the `Dial` seam (SimNet), never a vendor and never a port: a listed `wss` host opens,
an unlisted one and a 3xx are refused before any frame, a silent peer is closed by the machine's bound, an oversize
frame closes the stream said; the restart row for [the-inbox-is-the-dedupe] and a handover row for
[an-ack-goes-on-its-socket].

### 5b. The streamed-response face (D m/83283 (2); ergon:M/connector-host-streamed-response)

A product that reads an HTTP answer as it arrives (an SSE stream, a remote MCP server's streamable HTTP) reads it
through this client too, never a client of its own, and never over a TLS stream it dialled itself.

**The face** (`Client::streamed`, anemnez-connector-host). One request, on the same path as `Client::send` up to the
response's head: the URL admitted against the list before any dial, https only, TLS verified, redirects followed on
the list only, credentials kept with their origin.
<!-- claim: a-streamed-request-goes-through-the-one-door -->
- **[a-streamed-request-goes-through-the-one-door]:** a URL off the list, not https, or an IP literal is refused by
  name before any dial, as a request's is.
- **Bounded opening:** the dial, TLS, the request and the response's head within its `bound` on the injected clock, or
  `NotSent` (no byte written) or `Unclear` (written, no head).
<!-- claim: a-streamed-body-is-bounded-by-progress -->
- **[a-streamed-body-is-bounded-by-progress]** (rule 4): past its head, `Streaming::next` says each chunk as it
  arrives, and `Silent` once its `silence` passes on the injected clock with nothing said: never a total-time bound, so
  a body that keeps saying something runs as long as it does. A body that ends, breaks or falls silent is over, said
  again on every read, and its connection is closed at once.
<!-- claim: a-dropped-stream-closes-its-connection -->
- **[a-dropped-stream-closes-its-connection]:** `next` is cancel-safe, so a host awaits it beside its drain signal,
  and dropping a `Streaming` closes its connection: closed on drain, never read on.
- What a chunk means (SSE's `data:` lines, a JSON-RPC message) is the caller's; a chunk's edges are the wire's.

### 5c. The upload face: a request body streamed from a file (D m/83287; ergon:M/connector-host-file-request-body)

A product that sends a body too large to hold (an object tier's PUT of many GB to S3, R2 or a MinIO on loopback) sends
it through this client too, from its file, never read into memory whole.

**The face** (`Client::upload(Upload)`, anemnez-connector-host). `Upload::new(method, url, file, silence)` names the
file; headers, `max_body` (`UPLOAD_ANSWER_MAX` by default) and credential headers are set on it after. The URL is
admitted as every request's (a loopback entry's plain http included), redirects follow the list only, and credentials
stay with their origin. The answer is read whole up to `max_body`, as `Client::send` reads one.
<!-- claim: an-upload-is-its-file-whole -->
- **[an-upload-is-its-file-whole]:** the file's length is read before the request is written and said as its
  `Content-Length`; the body is read from the file in frames of `UPLOAD_FRAME` as the connection takes them, and a
  file that ends before its length breaks the body rather than sending it short.
<!-- claim: an-unreadable-upload-is-never-dialled -->
- **[an-unreadable-upload-is-never-dialled]:** a file that can't be read (absent, unreadable, not a file) is refused
  `BodyUnreadable` by name before anything is dialled.
<!-- claim: an-upload-is-bounded-by-progress -->
- **[an-upload-is-bounded-by-progress]** (rule 4): the exchange is bounded by `silence` of no progress on the injected
  clock, never by size or total time: each time it passes with no more of the body taken, the upload is over,
  `Unclear` once a byte was written (read back by value, rule 5), else `NotSent`. The answer's wait counts as one
  silence, since a store answers as the last frame lands.
<!-- claim: an-upload-redirect-resends-or-drops -->
- **[an-upload-redirect-resends-or-drops]:** a 307 or 308 opens the file again and sends it whole from its start; a
  301, 302 or 303 turns the request into a GET with no body, as every request's redirect does.

### 5d. The test face (feature `testing`; M m/96026, for ergon:I/agora-egress-declared)

A product's rows reach a fake vendor through the real `Client`, its list, TLS and redirects and all, never a second
door made for tests. `anemnez_connector_host::testing`, behind the `testing` feature, which a product takes under
`[dev-dependencies]` only and never in its normal build, holds the one copy: `pki(names)` (a CA and a leaf, made in
memory at run time by rcgen, never written anywhere), `roots` and `acceptor` for its two sides, and `SimDial`, a dial
onto anemnez-sim's network. This crate's own rows take them from there, so no second copy remains.

<!-- claim: a-fake-is-reached-by-its-own-name -->
- **[a-fake-is-reached-by-its-own-name]:** the fake listens on the simulated network under the vendor's own name, so
  the client sends that name for SNI and checks the certificate against it, and no row holds a loopback port: a fake
  whose leaf names another host is never answered, and a host never granted is refused before any dial.

## 6. Bindings, the id map, reach and decide

Proposed in v0.6 for D's review, before code. Each is either a pure function or a fold, so none of them has a
deadline. The host reads config and the log and hands values in.

### 6a. Bindings (one key of the product's settings, `anemnez-config`, SHARED row 32)

Each `[[binding]]` carries the shared keys below; an adapter's own keys sit in its own table.

| Key | Meaning | At load |
|---|---|---|
| `id` | stable name: in audit records, refusals and the id map | unique, `[a-z0-9-]{1,40}`, refused by name otherwise |
| `host` | the vendor's host (github: `github.com` or a GHES host; jira: the site) | must be one of the product's `[[egress]]` hosts |
| `scope` | the vendor's reach units it reaches, and no others: owners (github), projects (jira), a team or a team and channel (slack), chat ids with their sign kept (telegram) | non-empty, lowercase, no wildcard, no overlap |
| `credential` | a `secret://<registry>/<name>` reference, plus the adapter's kind (app, token, basic) | the registry is read from the ref; a config that states another is refused (github INIT §3b) |
| `edge` | `value` or `jwt` | a `work`-registry github binding with `value` is refused (N's must 1) |
| `policy` | the org's rules as data: `title_pattern`, `merge = "person"`, `close = "auto" \| "confirm"` | a pattern is anchored at the start and capped at 512 bytes at load. It rules how a title begins (a ticket key, `^[A-Z]+-[0-9]+ `); one that also ends with `$` rules the whole title (D's nit [title-anchored-both-ends], m/69556) |
| `words` | **the vendor-bound text fields this binding allows** (D's [mirror-opts-in-to-words], m/65164) | default `[]`; only names from the adapter's closed list |

- **`words` defaults to none.** For jira, the closed list is `outcome` and `why`. With `words = []`, the mirror says
  `finished` or `returned` and nothing a lane wrote. A lane's words leave for a vendor only when a person lists the
  field in that binding. The list's names are checked against the adapter's closed list, so a typo is refused at load,
  never read as "none".
- **Org-bound is never a key.** No binding key turns reach on or off (6c).
- **Who counts as a person is never a key** (github INIT §3b, D m/9). A vendor user id becomes a person only by an Iris
  `person_act` recorded in the chain. A binding may list ids for display only.
- **An inbound message is data** (D m/78158, ruling 6). A chat message, a comment or a webhook body is never the
  person's authority, whoever's account it came from. It only maps or acts as a person through an Iris `person_act`
  at the card.
- **Scope is the vendor's reach units** (D m/78158, ruling 7). The adapter names the unit and supplies
  `contains(a, b)`, so overlap knows that a Slack team holds its channels. The shared rules stand: non-empty,
  lowercase, no wildcard, no overlap. A chat binding is one bot, owned by one agent (m/78188). Its target is
  (bot, unit), so two agents' bots may share a chat, and overlap is judged per bot. The bot's own shape is
  TELEGRAM.md's.
- **One case.** A `host` or `scope` entry not in lowercase is refused at load (D m/66444), so matching and overlap
  compare one form.
- **One binding per target.** Two bindings whose scopes overlap on the same host are refused at load, by name, overlap
  judged by the adapter's `contains`. So the decide step's "exactly one binding" can't be met by config ordering.

<!-- claim: bindings-load-whole-under-their-schema -->
**The file loads whole, under its schema** (`anemnez_connector_host::bindings::load`; E's should
[first-reader-reads-schema], m/67584). It is read through anemnez-config (SHARED row 32). A schema above this build's
refuses the file by name. Within it, an unknown top-level key is skipped and WARNed once, and an unknown key inside a
`[[binding]]` closes that binding: it is left out, WARNed by name, and acts for no one, so a key a newer build added
never loosens an older one. The adapter's own table (`[binding.<adapter>]`) is the adapter's and never unknown. Every
other fault in any binding refuses the whole file by name with its fix: the id's shape, a host the manifest's egress
doesn't list, a wildcard scope, a credential that isn't `secret://<registry>/<name>`, a `work` binding on the `value`
edge where the adapter needs `jwt`, a word outside the adapter's closed list, a title pattern that isn't anchored, is
past 512 bytes or doesn't compile, an unknown policy value, and `decide::check_bindings` (one id, lowercase, a
scope, one binding per target).

<!-- claim: bindings-are-a-key-of-the-settings -->
**Bindings are a key of the product's settings** (`bindings::Declared`; D m/79273, the manual §5.3). A product declares
`binding`, an array of the tables above, in its one key table (`Key::host("binding").restart()`), so it is read in the
product's layers, `config explain` says which layer set it, and no file of its own is written or shipped. The value is
held as written and judged only by the loaders, so a malformed binding is refused by name and the product acts for no
one, while the settings around it stand. An array is one leaf of the merge: a higher layer replaces every binding whole.
`accounts.toml`, the file this replaces, is read by the same loaders until each product has moved.

<!-- claim: a-chat-binding-overlaps-only-its-own-bot -->
**A chat binding overlaps only its own bot** (`bindings::load_per_bot`; D m/78188). A chat adapter (Slack, Telegram)
never picks a binding by its target: a call goes through the caller's own bot (CHAT.md §2). So two agents' bots may
reach one chat or one workspace, and its overlap is judged per bot: `decide::check_bindings_by` with two bindings
paired only when they name one credential. Every other check is `load`'s, unchanged, and `load` itself still refuses
two bindings reaching one target, whoever's they are. Its answer, `PerBot`, never hands out the whole list: `PerBot::bot(reference)` answers
the caller's own bot's bindings, and that is what a chat adapter hands `decide`, so its by-target choice never sees two
agents' bots (J m/82564, E m/82571). A `TwoBindings` there is one bot bound twice, and its fix says so.

<!-- claim: a-chat-adapters-bots-load-one-per-agent -->
**A chat adapter's bots load one way, one per agent** (`bindings::load_by_agent`; S's [one-bot-loader], placed by M
m/83391). Over `load_per_bot`, it reads each binding's `[binding.<adapter>]` table through the adapter's `AgentRecord`
(its one serde record and the agent its table names) and answers `ByAgent`: each agent's `AgentBot` (its binding,
token and table), and the `PerBot` decide reads. Refused by name, the whole file acting for no one:
`binding-not-a-bot` (no table, its fix naming the adapter's keys), `bot-without-agent`, `bot-without-token`,
`agent-bound-twice`, and, when the adapter gives its token rule, `token-not-the-agents`: an agent's bot names only its
agent's own token, so no agent speaks with another's (S's [token-is-its-agents]). An adapter's other checks of its own
table (Slack's app token) stay in the adapter.

### 6b. The id map (a fold over the registry's chain)

Org-bound targets leave the host only as an opaque id (E m/63133). The map from `(host, vendor key)` to opaque id is
records on the registry's replicated chain, the same log as the audit records (§1, rule 7). The fold is pure:
`IdMap::fold(records) -> IdMap`.

<!-- claim: an-id-maps-first-record-wins -->
- **Minting.** A new id is 128 random bits from the host (`tracker:` or `forge:` plus base32). It is appended as
  `Mapped { id, host, key, binding }`. **The first record for a `(host, key)` wins.** A later record for the same key is
  folded as a duplicate: never a second id, and counted.
- **An unanswered mapping append is settled by value** (rule 5), as the watch settles: the host reads the chain for
  `(host, key)`.
  - Our id there: landed.
  - None: append again with the same id.
  - Another id: adopt it. Another holder minted first, and first-wins makes theirs the id. Nothing is lost.
  So two holders racing across a failover agree, and nothing needs a lock.
- **A vendor key that moves** (a GitHub repo renamed, a Jira issue moved to another project) gets a `Moved { id, key }`
  record. The id stays, so Ergon's `tracker:<id>` never changes.
- **Reads.** `id_of(host, key)` and `key_of(id)` are served only by the owning extension on its host. The map never
  appears in a fact, a post or an event body.
<!-- claim: an-id-is-unknown-only-once-the-chain-is-read -->
- **Resolving an id a caller hands back** is `IdMaps::resolve(id, bound) -> Resolved`: `Key { host, key }` from the
  fold, else after reading the chain to its tail, since another host may have minted it since this fold last read.
  `Unknown` is said only once that read is whole, so an id this server never minted is refused by value. A read that
  doesn't reach the tail within the bound, or a broken chain, is `NotYet` with why, never `Unknown` (rule 5). Rows:
  another host's id resolves through a stale fold, a page at a time; an unminted id is unknown only once read whole.

<!-- claim: a-mint-never-gives-a-key-two-ids -->
<!-- claim: the-first-mapped-wins-by-value -->
**The host** (`anemnez_connector_host::idmap_host::IdMaps`, v0.7): the fold, kept current from the chain records the
caller feeds it (`apply`), and `mint(host, key, binding, bound) -> Minted`. It answers at once from the fold when the
key has an id. Otherwise it draws the 128 bits from the product's injected random source and appends `Mapped`
through `Registry` (§4's host), conditional on the tail seq its fold was current to. Then it steps by value:
- `Recorded`: the id is ours, and no other `Mapped` for the key can be before it, since the tail hadn't moved.
- `Refused(Moved)`: another record landed first. Read to the tail, apply, and step by `IdMap::settle`: `Theirs`
  adopts the other id, and `Absent` appends again, the same id, at the new tail.
- `Unclear`: read the chain the same way. `Ours` is the id.
- `Refused(Fenced)`: deposed, `NotYet`, and the host stops.

The pure decision is `settle`'s; the host only loops, on Backoff, inside `bound`. **The fold's rule is the second
wall:** the first `Mapped` for a key on the chain is its id, and a later one is folded away, counted and said. So
even a chain written by a broken host never gives a key two ids, and settle's `Theirs` is always the first. A caller
never sends a write that names an id until `mint` answers `Id` (an intent names its id). One mint per `(host, key)`
is in flight in one process; a second caller for the same key waits on the first's answer only until its **own**
bound, then answers `NotYet` (M's should [the-second-caller-has-its-own-bound], rule 4). Rows: two hosts with a
stale fold race a mint for one key, and both answer the first `Mapped`'s id; a walk interleaves two mints'
appends, reads and refusals, and holds that every answered id is the chain's first for the key.

**The chain a product runs it on** (`anemnez_connector_host::idmap_log::LogMapChain`; M m/85708, rule 12): the one
`MapChain`, on the product's own embedded hydramq-log at `<data>/idmap`, owned as the calls log's is (`owned`), so
no product writes its own (rule 2). One stream; a record at position `p` is seq `p + 1`, and the tail is the stream's
next position. An append is conditional on the tail through hydramq-log's expected position (`Moved` with the tail
now), and carries its fence in the entry: one older than the tail's, the newest since fences only rise along the
chain, is `Fenced`. The condition holds only within the one owner: hydramq-log admits one writer per partition and
the owner's thread runs each ask whole, so across instances the Holder's fence is what deposes the older holder.
Each ask is bounded by its caller's bound, past it `Unclear`, and a read the disk failed is `Unclear` too; a record
that reads but isn't the id map's is a broken chain, `Refused` by name on an append and on a read (`Since::Refused`,
which `IdMaps` answers as `NotYet` naming it, never reading again). The log keeps no retention, since a dropped
`Mapped` would give its key a second id: it grows with the map, against the host's disk budget (rule 12). Rows: an
append lands only at its tail and under the newest fence, every record reads back by seq after a restart, a broken
record is said by the read and the mint, and `IdMaps` mints one id per key over it across two holders.

**Breaking in 0.13** (M's [since-gains-a-variant-breaking], m/85825): `Since` gained `Refused`, and `Since` and
`Appended` are `#[non_exhaustive]` from here, so a crate outside anemnez-connector-host that matches either needs a
`_` arm; the next variant is additive.

### 6c. Reach (adopted: `hydramq_message::Reach`, MESSAGE.md §7)

`reach_of(host, owner_or_project, swarm_orgs) -> Reach` is pure and denies by default.

<!-- claim: reach-is-the-types-never-configs -->
- It is `Swarm` only when the product's `[swarm] orgs` names that exact `host/owner` (github; when absent:
  github.com/anemnez, github.com/prova-rs, github.com/archetect) or that site (jira: none named today).
- Everything else is `OrgBound { org: Some(<binding id>) }`.
- Every fact the extension emits is stamped with it (hydramq-message's `Stamp.reach`), so the router, `stoa::post` and
  Ergon guard on one value.
- **Two kinds of fact, two types.** A fact that may leave the host (`Swarm`, or `OrgBound` to its org's sinks)
  carries only the opaque id and states (`approved`, `changes`, `stale`, `finished`). Its emitter is a typed
  constructor that takes no free text, so the guard is a type, not a check someone remembers.
- **A vendor's words are never in a fact** (EVENTS_STANDARD §2.4; G direct m/18). A comment's body, a login, a
  PR's address: a fact carries a reference to them, served by the extension under the reader's grants. For an
  org-bound binding they live in the extension's **host-local store**, which isn't replicated and is read only
  through its API on that host, by cursor (rule 12). The store's placement is the guard. No `Reach` variant is needed,
  G rules, and the store is not a declared events kind.
- **The words store has one implementation** (D m/78158, ruling 5): `anemnez_connector_host::words`. It is a host-local,
  unreplicated log on hydramq-log (rule 7), read through the owning extension's API by cursor. It has four users,
  github, jira, slack and telegram, so it is shared from the start (rule 2) and no extension keeps its own. Its size
  counts against the host's disk budget (rule 12).
- **An org-bound binding is pinned to one host** (D's [reference-after-the-holder-moves], m/66072). Its config, its
  credential (Ladon's sealed copy, which answers `not-held-here` elsewhere, N m/65265), its host-local store and its
  watch all live on that host. Its holder is elected among that host's instances only, so a failover elsewhere never
  takes it.
  <!-- claim: an-org-bound-reference-is-answered-by-name-off-its-host -->
  - A reference read on another host is answered `OnHost { host }`, by name: "ask there". Never empty, never Unclear.
  - With its host down, the binding is down. Its calls and references answer `HostDown { host, since }`, said once into
    Health, never failed over.
  - A store whose host is retired answers `Gone { host }` for every reference into it.
  - The store is never copied to another host to keep a reference alive: that would undo the guard.
  A Swarm binding isn't pinned: its holder moves with the leader, and its references are served wherever it leads.

### 6d. decide (a pure function)

`decide(&Request) -> Decision`. A `Request` is `{ caller: Caller, method: Method, target: Target, grant: Consent,
bindings: &Bindings, args: &Args }`. The host fills `grant` from anemnez-consent's answer for (caller, capability,
target). **Iris never sees a token, and decide never calls consent.**

The answer is `Allow { binding, reach, fields }`, where `fields` is the vendor-bound words this call may carry, or
`Refuse(Vec<Unmet>)`. A refusal names **every** unmet precondition, each with its fix and whose it is (rule 15), never
just the first.

| Unmet | When | Fix, and whose |
|---|---|---|
| `NoGrant { capability, resource }` | consent answered Deny or no grant | `iris raise <capability> <resource>`; the person's |
| `GrantAsks { card }` | consent answered Ask | the card raised; the person's |
| `NoBinding { host, owner }` | no binding's scope holds the target | a person adds one in `accounts.toml` |
| `CrossesRegistry { binding, caller_registry }` | the binding's registry isn't the caller's | none: refused by design (github INIT §3b) |
| `NeedsVerified { binding }` | a write through a `work`-registry binding by a `claimed` caller | verified principals (I, M); until then refused |
| `Policy { rule, fix }` | `title_pattern` unmatched; merge without a person's act | the rule says its fix |
| `TitleUnchecked { binding }` | a write through a binding with a `title_pattern` the host never checked: fail closed (D m/66444) | the extension's host |
| `WordsNotAllowed { fields }` | the args carry a text field the binding's `words` doesn't list | the binding's owner lists it, or the caller drops it |
| `PersonActOnly { method }` | merge, or a mapping of a person, not from a `person_act` | the person, at the card |

<!-- claim: decide-never-allows-a-claimed-work-write -->
<!-- claim: a-refusal-names-every-unmet-precondition -->
<!-- claim: no-lane-words-leave-without-the-bindings-list -->
Its invariants, held in rows and a walk over (caller strength, consent answer, bindings, method, args):
- Allow names exactly one binding, and that binding's scope holds the target.
- A write through a `work` binding is never allowed for a `claimed` caller.
- `fields` is always a subset of the binding's `words`. A field outside it never reaches the call kernel, so the
  mirror's comment is built from `fields` alone.
- Refuse lists every unmet precondition: a request with two faults names both.
- `reach` is always `reach_of`'s answer, never an argument.

**Where it runs.** The API plane, after `caller::judge` and before the call kernel's `Start` (§1). The intent record
(§1) carries the decision's binding, grant id and reach, so the audit chain shows why each write went out.

<!-- claim: decide-host-fails-closed -->
**Its host** is `anemnez-connector-host::decide_host` (M m/81853). The seam is `Consents` (grants read and judged for
(subject, capability, resource); a card raised and awaited), defined in the host crate; its iris-client implementation
lives outside the SDK, since iris-client depends on this crate's dependents. It does only the I/O: the caller's
strength is `Verified` when a token proved a principal or the name is proven at least `Placed` (a claim stays
`Claimed`; M m/81922), the card shows the product's summary of the act (capped at 200 characters, never a token), and the whole Request goes to `decide`, whose answer
comes back unfiltered. It fails closed by value: a grants read unanswered within `read_within`, or answered an error,
fills no grant (`NoGrant`); a card that couldn't be raised is the same; a card unanswered within the method's
`ask_within` is `GrantAsks { card }`, left open for the person, and its await is dropped, so a late answer never
reaches the ended call. Every wait is cut to the call's own deadline less the send's room (`Bounds::until` less `keep`,
the call kernel's `total_until` and its `min_bound`; M's decide-inside-the-calls-bound), and one with no room left isn't begun (`no-room-to-decide`), so
deciding never spends the bound an Allow needs to be sent. What it couldn't read comes back beside the decision, by name, for the product's audit.
call_host is unchanged: the product hands the Allow's binding and grant into its own `Calls::append_intent`.

## 7. Next

v0.8's pieces, each a kernel or host change behind D's ruling, for the chat extensions (S and T), in order:
1. [path-credential] in the egress client (§5), since a token in a path must never reach a log.
2. Buckets per call (§2; built, `buckets.rs`), then the long-poll `Poll` (§4).
3. The words store (§6c).
4. Scope's `contains` (§6a).
5. The rotating token (§3), once N's `rotate` edge lands.
6. decide's host (§6d), for github-extension's PR writes and slack-extension's posts; Minion's own consent host folds
   onto it later (I's call).


The stream face and machine (§5a), for slack-extension S1: the machine first, then the face. The host crate: the egress client (§5), then the holder wiring (row 70, from `anemnez-swarm-client`, J's should), the
recovered intent naming the outcome it closes (D's row), and Ladon's refusal names (N m/65265, `is_refusal`).
