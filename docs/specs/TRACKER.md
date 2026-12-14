# TRACKER.md: anemnez.tracker.v1, the tracker-neutral contract

Status: v0.4, M, 2026-12-14. v0.4 takes E's review of the crate (m/93368): its must
[a-retry-never-undoes-a-persons-move] reads the intent property beside the status, before a move and in the read-back,
so a retry after a lost answer never moves an issue over a person, and a move and a move back reads as what it is (§4);
its should [one-intent-is-remembered] says how long a retry is safe; and its should [same-intent-other-words] refuses
the same intent with other words, `intent-taken`, by the digest the marker carries (§4, §5). v0.3 takes D's must
[absent-only-past-the-bound] (m/79509, as for CHAT.md m/79470): a write reads as not landed only once its call's whole
bound has passed (§4). v0.2, ruled by D (m/79437) and approved by M (m/79438, m/79508), folds in D's must (Apply checks
the issue first) and should (a move and back reads as no move, and that is accepted; taken out in v0.4, E m/93368, since
the intent property reads it), M's four shoulds (Apply carries its intent, the read-back is bounded, Unclear and
`throttled` are named, every rule has its claim) and M's nit (a status with no category is refused by name), and records
D's rulings on v0.1's three questions (§6). v0.1: the first draft, for D's ruling before any code (D m/79215, ruling 2).

`crates/anemnez-tracker` holds what any issue tracker answers, so its readers never learn which tracker did. The
first readers are agents on the host (through Agora) and jira-extension's own intake and mirror. jira-extension
serves it first; Linear or GitHub Issues would be other implementations, and Ergon wouldn't notice. The plans that
ask for it are jira-extension `docs/plans/INIT.md` §2 and `docs/specs/JIRA_EXTENSION.md` §4. Where it lives is D's
ruling on m/79215: here, beside `anemnez-forge` (FORGE.md), with M as steward.

## 1. Shape (as FORGE.md §1)

- **The protos are text.** They live under `crates/anemnez-tracker/proto/anemnez/tracker/v1/` and are exported as
  `protos::FILES`, the way anemnez-forge exports its own, and written by `anemnez_extension::protos::write_files`, the
  one writer (never a `write_all` of its own: rule 2). A consumer writes them beside
  anemnez-extension's and generates its own stubs. Generated stubs ship here only once two consumers want the same
  ones, as a feature of this crate, never as a second copy (rule 2).
- **Every method carries extension.v1's options** (effect, callers, permission, result and, where it matters, route).
  The protos import `anemnez/extension/v1/options.proto` and never copy it.
- **What only one tracker has stays in that tracker's contract.** JQL, custom fields, resolutions, workflow and
  transition ids are `jira.v1`, served by jira-extension, never here. A neutral method takes neutral words: a target
  status by its binding's name for it, never a vendor's transition id.
- **Versioning.** The crate is released at the workspace version, like the rest.

<!-- claim: every-tracker-method-passes-the-descriptor-check -->
**Every tracker method passes the extension contract's descriptor check.** tracker.v1's own descriptor set, built by
protoc from the text a consumer gets, is run through `anemnez_extension::descriptor::check_descriptor`. So a method
with no effect, or an unbounded collection, is red here before any product serves it.

## 2. Ids: the tracker's key stays on the host

An issue is named on the host by `{ binding, key }`, where the key is the tracker's own (`PROJ-123`). Nothing of the
issue leaves the host. Ergon holds only `tracker:<opaque id>`, minted by the id map (CONNECTOR.md §6b; ERGON.md
an-org-bound-product-writes-only-opaque-stand-ins), and this contract never carries that opaque id back to a key for
a caller off the host.

<!-- claim: every-answer-carries-the-current-key -->
**Every answer carries the issue's current key.** The key a caller types is a request, never the resource. A tracker
renames keys when an issue moves projects, so every method resolves the key first, and the consent resource is minted
from the key as the tracker answers it now (JIRA_EXTENSION.md §4, CONSENT.md). An answer always carries the current
key, so a caller holding an old one learns the new one.

## 3. Services

Every method is `callers: AGENT`: an agent's own call on the host, under its own identity. A product caller is a
change to this contract, as FORGE.md §2 says for forge.

Each service is a shared contract of its own (CONTRACT.md one-describe-serves-several-contracts), so a product serves
the three beside its own with no `contract-twice`: `Issues` is `tracker`, `Comments` is `tracker_comments` and
`Transitions` is `tracker_transitions`, and their tools flatten to `tracker_<op>`, `tracker_comments_<op>` and
`tracker_transitions_<op>`, as forge's `PullRequests` is `forge_prs`. All three are in one proto,
`anemnez/tracker/v1/tracker.proto`.

**Issues (phase 1, jira-extension J1).**
- `Get { binding, key }`: one issue, as `Issue { key, title, body, status { name, category }, labels, updated, url }`.
  `body` is bounded: a body past the bound is cut, and the reply says where (`body_cut_at`). Comments are read with
  `Comments.List`, never here. `effect: READ`, permission `tracker.read` under I's `tracker` consent kind
  (issue → project → site; asked as `jx-consent-tracker-kind`).
- `category` is the neutral status: `NEW`, `IN_PROGRESS` or `DONE`, Jira's three status categories. A tracker with
  more (Linear's backlog, triage and canceled) maps onto these three, and the vendor's own name stays in
  `status.name` (D m/79437, ruling 3).

<!-- claim: a-status-with-no-category-is-refused-by-name -->
**A status with no category is refused by name, never read as NEW.** A Jira status can carry no category. An issue in
one answers `uncategorized`, with the status's name, so a reader never takes it for new work.

**Comments (phase 2, J3's mirror).**
- `List { binding, key, cursor }`: newest first, a page at a time, `result: { cursor: {} }`.
- `Add { binding, key, body, intent }`: `effect: WRITE`, permission `tracker.comment`. The comment carries the call's
  intent id, with its body's digest, as a property the tracker keeps (a Jira comment property), so an unanswered add
  settles by value (§4).

**Transitions (phase 2, J3's mirror).**
- `List { binding, key }`: the moves open from the issue's current status, each by its binding name (`start`,
  `review`, `done`, `reopen`; JIRA's `[binding.transitions]`) and the status it leads to. `result: { bound: 32 }`.
- `Apply { binding, key, to, fields, intent }`: move the issue to the status its binding names `to`, filling the
  required fields given, and set the call's intent id, with its `to` and `fields`' digest, as an issue property (a Jira
  issue property) in the same move. `effect: WRITE`, permission `tracker.transition`.

## 4. A write settles by value (rule 5)

Neither Jira nor Linear takes an idempotency key, so an unanswered write is read back, never resent blind. Each write
is CONNECTOR.md §1's call machine; this contract names what it reads before and after.

<!-- claim: absent-only-past-the-bound -->
**Absent means not landed only once the call's whole bound has passed** (D's must, m/79509). Until the original call's
own bound (CONNECTOR.md §1's total bound) has passed, a call still in flight can land after the read-back, so a
read-back before then that finds no marker, or the issue still in `from` with no intent of ours, is Unclear, never
"retry": a retry then would double an Add. Once the bound has passed, the readings below hold. Apply is safe either way,
since it moves to a named status, but it waits for the bound too, so both writes settle by one rule.

<!-- claim: the-marker-carries-the-intent-and-its-words -->
**The marker carries the intent and a digest of its words.** The property a write sets holds the caller's intent id
and a digest (SHA-256, hex) of what it asked: Apply's `to` and its `fields` sorted by name, Add's `body`. The digest
says nothing the issue doesn't already show (its status, the comment itself), so it may sit on the tracker. A same
intent is judged by the digest, never by the tracker's own reading of the words: a body read back is cut past its bound
and may be reformatted by the tracker, and a status alone can't say which `to` moved it there.

<!-- claim: apply-reads-the-issue-before-it-moves -->
**Apply reads the issue before it moves it, its status and its intent property both** (D's must, m/79437; E's must
[a-retry-never-undoes-a-persons-move], m/93368). A same intent is a retry, so the marker decides before the status:
- our intent with another digest: refused `intent-taken` (below), and no call is made;
- our intent, in `to`: landed, found by its marker (`read_back`), and no call is made;
- our intent, in any status but `to`: this move landed and someone has moved the issue since. It answers lost, with
  the status it is in now and no `from` (this call read none), and no call is made, so a retry is never a move over a
  person;
- no intent of ours, in `to`: landed (`already`), and no call is made, so a retry after a lost answer is never a second
  move;
- no intent of ours, elsewhere: the status it read is kept as `from`, and the move goes.

<!-- claim: an-intent-is-remembered-until-the-next-apply -->
**An Apply's intent is remembered until the next Apply on that issue** (E's should [one-intent-is-remembered],
m/93368). The issue keeps one intent property, so a later Apply, anyone's, writes over it, and an older intent asked
again is no longer known: it reads as a fresh ask, and moves an issue that isn't in `to`. A retry is safe until the next
Apply on that issue, never after it. An Add's intent is kept on its own comment, so it is known while that comment is
among the newest the read-back reads (below), and a retry is safe for as long.

<!-- claim: the-same-intent-with-other-words-is-refused -->
**The same intent with other words is refused `intent-taken`, never answered as the first** (E's should
[same-intent-other-words], m/93368; the pattern is Jobs' `call-id-taken`, CONTRACT.md a-product-holds-its-long-calls).
Answering the first outcome would tell a caller its new words were up. Add tells it when the comment found by the
intent carries another body's digest; Apply when the issue's intent property is ours with another digest of `to` and
`fields`. The refusal names the intent and the digest the first request kept, never its words. It is caught while the
intent is remembered (above): past that, the intent is free.

<!-- claim: an-unanswered-apply-settles-by-its-marker -->
**An unanswered Apply settles by reading the issue, its status and its intent property** (D m/79437, M's
[apply-carries-intent]; E m/93368):
- in `to` with our intent property: landed;
- in `to` with another intent, or none: someone else moved it there. It's said as theirs, never as our landing (only
  our own bytes are landed), and the outcome the caller wanted holds, so nothing is retried;
- still in `from` with our intent: it landed and someone moved it back. It's lost to them, said, and never retried;
- still in `from` with no intent of ours, past the call's bound: not landed, so retry;
- in any other status: someone else moved it elsewhere, after our move (our intent) or instead of it (none). It's lost
  to them, said, and never retried.

<!-- claim: an-unanswered-add-settles-by-its-marker -->
**An unanswered Add settles by reading the issue's comments for its intent property** (M's [settle-read-bounded]):
newest first, at most 2 pages of 50, from the tracker's comments (never its search, whose index lags). Found means
landed; absent within the read's bound, once the call's own bound has passed, means not landed, so retry; the bound reached means Unclear, by name.

<!-- claim: a-read-back-that-cannot-answer-is-unclear -->
**A read-back that can't answer is Unclear, never lost** (M's [unclear-and-throttled]; CONNECTOR.md §1's state). The
write's outcome is said as `unclear`, with its intent id, and settles at the next read that answers.

## 5. A refusal teaches (rule 15)

<!-- claim: every-refusal-names-its-cause-and-fix -->
**Every refusal names its cause and its fix:**
- `not-found`: no issue with that key on that binding, or the key moved and the old one no longer resolves;
- `no-such-transition`: the workflow has no move to `to` from the current status, with the moves it does have;
- `required-field-missing`: the move needs fields, each named;
- `not-granted`: the caller holds no grant at this resource, with the capability it needs;
- `uncategorized`: the issue's status has no category, with the status's name (§3);
- `throttled`: the tracker asked us to wait, with its `retry-after` (Jira's 429, CONNECTOR.md §2). Nothing was
  written; ask again after it;
- `intent-taken`: the intent was first asked with other words (§4), with the intent and the digest the first request
  kept, never its words. Nothing was written; ask with a new intent, or again with the first request's words.

## 6. Ruled (D m/79437)

1. **No Intake service.** Intake is jira-extension's own watch (CONNECTOR.md §4), and its outcomes are events on its
   own log (EVENTS_STANDARD §5). A tracker-neutral intake event is named here only once a second tracker wants it.
2. **No people in v1.** An issue's assignee and reporter are the tracker's own user ids. They come only with the Iris
   person_act mapping to Prosopon principals (D m/78158, ruling 6).
3. **Three categories.** The one reader that must tell canceled from done is jira-extension's own intake, choosing
   between an Ergon item's done and dropped. It reads that from jira.v1's resolution, never through this face.
