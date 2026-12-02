# CONNECTOR: what an extension that speaks to an outside service shares

Status: v0.1, K, 2026-12-02. Machines first, for review before code (MACHINES.md; house rule 1).
Home ruled by M (K–M direct m/11): `anemnez-connector` (the kernels, `role = "kernel"`) and
`anemnez-connector-host` (the egress HTTP client and the holder wiring), in this workspace.
Users: github-extension and jira-extension (EXTENSION_FORM's connector switch, form = product), each an
adapter over these. Two users from the first day, so this is the shared home (rule 2), never two copies.

## 0. What is shared, and what isn't

| Piece | Here | Adapter's |
|---|---|---|
| call: one outbound request, fenced, resolved by value | §1 machine | which methods write, the read-back request |
| rate: when the next request may go | §2 machine | reading the vendor's headers into a `Signal` |
| token: a credential's life | §3 (next) | the grant (Ladon jwt edge for github, value edge for jira) |
| id map, bindings, decide | §4 (next) | the vendor's keys and scopes |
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

One outbound request, from built to settled. One machine per request; the adapter runs many.

**Input, at build:** `Request { kind: Read | Write, idempotency_key: Option<String>, attempts: u32 }`.
The holder covers writes only (D's must): a Read never asks for a fence.

**States**
- `Built { attempt }`: not yet sent.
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
- `ReadBack { now, read }`: `read` is `Ours` (our write is there: landed), `Absent` (retry),
  `Theirs` (another value stands: lost, named), or `Unclear`.

**Actions:** `Send { bound, idempotency_key }`, `SendReadBack { bound }`, `Wait { until }`.

**Transitions (the ones that matter)**
- `Built` + `Go` on a Write: refused `NotLeading` if `fence` is absent or `fence ≤ now`; refused
  `FenceTooShort` if `fence − now − margin < policy.min_bound`; otherwise `Sent` with
  `bound = min(policy.bound, fence − now − margin)`. The call never outlives the fence (D's must,
  as Herald m/63902, m/63912), and the same check runs again before each retry and each read-back.
- `Sent` + `Answered(Ok)` → `Done`. `ClientError` → `Refused(Vendor(code))`, said, never retried.
  `Throttled` → `Waiting` until the rate machine's `until` (§2), not counted as an attempt's failure.
  `ServerError` on a Read → `Waiting` on Backoff; on a Write → `Unclear` (a 502 may have landed).
- `Sent` + `NotSent` → `Waiting` on Backoff (attempt + 1). `Sent` + `Lost` or the deadline on a Write
  → `Unclear`; on a Read → `Waiting` on Backoff (a read has nothing to land).
- `Unclear` → `Reading` (`SendReadBack`), fenced as a send is. `ReadBack(Ours)` → `Done`;
  `Absent` → `Waiting` then retry, with the same idempotency key; `Theirs` → `Refused(Lost)`;
  `Unclear` or the read's deadline → stays `Unclear`, read again on Backoff.
- Any retry past `policy.attempts` → `Refused(GaveUp { last })`, naming the last state.

**Deadline:** `Waiting.until`, `Sent.deadline`, `Reading.deadline`, or the next read-back's time.

**Invariants (`check()`):** no `Sent` or `Reading` Write without a fence that covers its deadline;
attempt never exceeds `policy.attempts`; a Write only reaches `Done` from an `Ok` answer or a read-back
of `Ours`; a Read never enters `Unclear` or `Reading`; settled states take no event.

## 2. rate

When the next request to one vendor account may go. One machine per (binding, bucket).

**States:** `Open { remaining: Option<u64> }`, `Throttled { until, why }`.

**Events:** `Answered { now, signal }`, where the adapter reads the vendor's headers into
`Signal { retry_after: Option<Duration>, remaining: Option<u64>, reset_in: Option<Duration>, limited: bool }`
(GitHub: `retry-after`, `x-ratelimit-remaining`, `x-ratelimit-reset` less the host's wall now; the
secondary limit's 403 is `limited`. Jira Cloud: 429 with `Retry-After`). `Tick { now }`.

**Asked:** `may_send(now) -> Gate { Go | Wait(until) }`.

**Transitions**
- `limited` with `retry_after` → `Throttled(now + retry_after)`.
- `limited` without it → `Throttled(now + Backoff::next_delay(streak, jitter))`, the streak counted here,
  jitter handed in.
- `remaining == Some(0)` with `reset_in` → `Throttled(now + reset_in)`.
- Every wait is capped at `policy.max_wait`; a vendor asking longer is said as `Throttled { why: Capped }`,
  so a bad header never parks the connector for a day.
- `Tick` at or past `until` → `Open`. Any non-limited answer resets the streak.

**Invariants:** `until` never later than `now + max_wait` at the time it was set; `Open` has no streak
older than the last answer.

## 3. Next, after these two are reviewed

token (Absent → Fresh → Refreshing → Fresh | Expired; github's re-answered life floor ttl/2 − 60 s, N),
id map (opaque id ↔ vendor key, on the replicated log, org-bound by type), bindings (`accounts.toml`,
`schema = 1`), decide (caller, grant, binding, policy, method → Allow | Refuse(named)).
