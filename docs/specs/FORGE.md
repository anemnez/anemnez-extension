# FORGE.md: anemnez.forge.v1, the forge-neutral contract

`crates/anemnez-forge` holds what any forge answers, so the readers (Horai first, then Ergon and Substrate scripts) never
learn which forge did. github-extension serves it today and gitlab-extension will. The plan that asked for it is
github-extension `docs/plans/INIT.md` §2a-b and §4. Where it lives is M's ruling on m/69554.

## 1. Shape (M's ruling)

- **The protos are text.** They live under `crates/anemnez-forge/proto/anemnez/forge/v1/` and are exported as `protos::*`
  as `protos::FILES`, written by `anemnez_extension::protos::write_files`, the one writer (rule 2). A consumer writes them beside anemnez-extension's
  and generates its own stubs. Generated stubs ship here only once two consumers want the same ones, as a feature of
  this crate, never as a second copy (rule 2).
- **Every method carries extension.v1's options** (effect, callers, permission, result and, where it matters, route).
  The protos import `anemnez/extension/v1/options.proto` and never copy it.
- **Versioning.** The crate is released at the workspace version like the rest. Its contract seats are D and E, with M as
  steward (REVIEW.toml).
- tracker.v1 (Jira, Linear) and chat.v1 (Slack) each get their own crate beside this one when their owners need them.

<!-- claim: every-forge-method-passes-the-descriptor-check -->
**Every forge method passes the extension contract's descriptor check.** forge.v1's own descriptor set, built by protoc
from the text a consumer gets, is run through `anemnez_extension::descriptor::check_descriptor`. So a method with no
effect, or an unbounded collection, is red here before any product serves it.

## 2. Discovery (phase 1)

`Accounts` lists the bindings the caller holds grants through. `Orgs` and `Repos` page by cursor. `Repo` answers every
repo with that name across the caller's accounts, never only the first, so Horai can refuse with each candidate and its
URL. Each listing returns every row it read, plus everything that kept it from being complete:
- a row the forge listed but this product couldn't read is returned with why;
- a listing cut short says where it stopped.

Every repo carries `archived`, so a reader can refuse a new home of an archived repo by name.

**Who calls it** (D's should [the-first-reader-is-admitted], m/71258). Every method is `callers: AGENT`: Horai reaches
Discovery through the agent's own call (`horai home` run in the lane's session, under that agent's identity), never
as horaid. A product caller (horaid asking on its own, for a sweep) is a change to this contract: `PRODUCT` with Horai
named on the allow-list and confined (`ApiFaces::confined`), reviewed by these seats.

## 3. PullRequests (phase 2)

`pull_requests.proto`'s `PullRequests` is a contract of its own, `forge_prs` (shared, so it serves beside Discovery's
`forge` and the product's own with no `contract-twice`; its tools flatten to `forge_prs_<op>`). `Open`, `Get`, `List`
(cursor, by head), `Update`, `Comment`, `Comments` (cursor) and `RequestReview`; `Merge` comes in its own change, as a
person's act (github-extension INIT §4 "Merge").

<!-- claim: a-forge-write-is-settled-by-its-call -->
**A forge write is settled by its call id, never sent blind** (house rule 5). `Open` and `Comment` take `call`, the
caller's own id, which the serving product writes into the body as a hidden marker (github-extension's is
`<!-- anemnez-call: <call> -->`), and each method says `repeat: same_by call`, so the same id again is the same call.
An answer lost on the way is read back from the forge by it: a pull request (or comment) carrying it is the call's;
for `Open`, an open pull request from the head into the call's base that doesn't carry it is `lost`, each one named,
judged as the forge judges a second one (GitHub refuses only the same head and base); anything else (none, a closed one
from a reused branch, an open one into another base) means it didn't land, and it is sent again. A read-back reads every
page, or it is no answer. Unsettled at the bound is `unclear`, never lost, and `List` by head (or `Comments`) with the
same id settles it later. `read_back` says when the answer was found that way. Every pull request and comment a read
answers carries the `call` its marker names, empty for one a person wrote.
An opened pull request the server couldn't read back whole says so: OpenReply's `unfilled` names each field of `opened`
it couldn't fill, as a `PullField` (PullRequest's own fields, one for one, held to its descriptor by a row), with a why
in a line each. It holds at most one per field (`anemnez_field.at_most: 13`), and it is empty when every field was read
(S m/88815, ergon:M/forge-open-reply-said).

Writes are `effect: ACT` (they change the forge, which the serving product doesn't store; options.proto's Effect) and
`permission: ASK`, under consent's `github` kind; reads are `READ`, `ALLOW`. Agents never approve here: approval is a
person's review on the forge (INIT §4).

Reviews, Checks and Statuses follow as their own reviewed changes, each against this check.
