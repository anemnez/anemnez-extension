# TRACKER.md: anemnez.tracker.v1, the tracker-neutral contract

Status: draft v0.1, S, 2026-12-08, for D's ruling before any code (D m/79215, ruling 2); M reviews it.

`crates/anemnez-tracker` holds what any issue tracker answers, so its readers never learn which tracker did. The
first readers are agents on the host (through Agora) and jira-extension's own intake and mirror. jira-extension
serves it first; Linear or GitHub Issues would be other implementations, and Ergon wouldn't notice. The plans that
ask for it are jira-extension `docs/plans/INIT.md` §2 and `docs/specs/JIRA_EXTENSION.md` §4. Where it lives is D's
ruling on m/79215: here, beside `anemnez-forge` (FORGE.md), with M as steward.

## 1. Shape (as FORGE.md §1)

- **The protos are text.** They live under `crates/anemnez-tracker/proto/anemnez/tracker/v1/` and are exported as
  `protos::*` with `protos::write_all`, the way anemnez-forge exports its own. A consumer writes them beside
  anemnez-extension's and generates its own stubs. Generated stubs ship here only once two consumers want the same
  ones, as a feature of this crate, never as a second copy (rule 2).
- **Every method carries extension.v1's options** (effect, callers, permission, result and, where it matters, route).
  The protos import `anemnez/extension/v1/options.proto` and never copy it.
- **What only one tracker has stays in that tracker's contract.** JQL, custom fields, workflow and transition ids are
  `jira.v1`, served by jira-extension, never here. A neutral method takes neutral words: a target status by its
  binding's name for it, never a vendor's transition id.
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

The key a caller types is a request, never the resource. A tracker renames keys when an issue moves projects, so
every method resolves the key first, and the consent resource is minted from the key as the tracker answers it now
(JIRA_EXTENSION.md §4, CONSENT.md). An answer always carries the current key, so a caller holding an old one learns
the new one.

## 3. Services

Every method is `callers: AGENT`: an agent's own call on the host, under its own identity. A product caller is a
change to this contract, as FORGE.md §2 says for forge.

**Issues (phase 1, jira-extension J1).**
- `Get { binding, key }`: one issue, as `Issue { key, title, status { name, category }, labels, updated, url }`.
  The body and its comments are bounded, and a reply that was cut says where. `effect: READ`, permission
  `tracker.read` under I's `tracker` consent kind (issue → project → site; asked as `jx-consent-tracker-kind`).
- `category` is the neutral status: `NEW`, `IN_PROGRESS` or `DONE`, Jira's three status categories. A tracker with
  more (Linear's backlog, triage and canceled) maps onto these three, and the vendor's own name stays in
  `status.name`. Whether canceled earns a fourth value is §6's question 3.

**Comments (phase 2, J3's mirror).**
- `List { binding, key, cursor }`: a page at a time, `result: { cursor: {} }`.
- `Add { binding, key, body, intent }`: `effect: WRITE`, permission `tracker.comment`. The comment carries the
  call's intent id as a marker the tracker keeps (a Jira comment property), so an unanswered add settles by value
  (§4).

**Transitions (phase 2, J3's mirror).**
- `List { binding, key }`: the moves open from the issue's current status, each by its binding name (`start`,
  `review`, `done`, `reopen`; JIRA's `[binding.transitions]`) and the status it leads to. `result: { bound: 32 }`.
- `Apply { binding, key, to, fields, intent }`: move the issue to the status its binding names `to`, filling the
  required fields given. `effect: WRITE`, permission `tracker.transition`.

## 4. A write settles by value (rule 5)

Neither Jira nor Linear takes an idempotency key, so an unanswered write is read back, never resent blind:
- **Apply.** Reading the issue: in the target status means it landed; still in the status it left means it didn't,
  so retry; any other status means someone else moved it, so it's lost to them, and that's said, never retried.
- **Add.** Reading the issue's comments for the intent marker: found means it landed; absent means it didn't, so
  retry.

Each is CONNECTOR.md §1's call machine; this contract only names what the read-back reads.

## 5. A refusal teaches (rule 15)

Every refusal names its cause and its fix:
- `not-found`: no issue with that key on that binding, or the key moved and the old one no longer resolves;
- `no-such-transition`: the workflow has no move to `to` from the current status, with the moves it does have;
- `required-field-missing`: the move needs fields, each named;
- `not-granted`: the caller holds no grant at this resource, with the capability it needs.

## 6. Open, for D's ruling

1. **Intake.** jira-extension's INIT names an `Intake` service in tracker.v1, but intake is the product's own watch
   (CONNECTOR.md §4), and its outcomes are Ergon stand-ins and events, not a method a caller invokes. I propose no
   Intake service: intake is jira-extension's own, and its events are said on its log by the events standard
   (EVENTS_STANDARD §5). A tracker-neutral intake event (`tracker.issue.taken`, `tracker.issue.dropped`) would be
   named here only once a second tracker wants it.
2. **People.** An issue's assignee and reporter are the tracker's own user ids. Mapping one to a Prosopon principal
   goes through Iris person_act (D m/78158, ruling 6), so I propose v1 carries no people at all, and adds them only
   with that mapping.
3. **A fourth category.** Is canceled a category of its own, or `DONE` with the vendor's name in `status.name`?
   I propose three, as Jira's, until a reader needs to tell canceled from done.
