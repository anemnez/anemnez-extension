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

PullRequests, Reviews, Checks and Statuses follow as their own reviewed changes, each against this check.
