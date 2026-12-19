# The extension contract

> The open contract an Anemnez extension is written against (MIT OR Apache-2.0). Every product is an
> extension (the User, 2026-11-05); this is what one offers its callers: **calls** (its own proto,
> with these options on its methods), **events** (one resumable stream), and **health** (state, with
> parts). It carries no platform: hosted on the Anemnez platform, an extension is reached, routed and
> granted by the platform's own pieces (anemnez-service `PRODUCT.md` for the hosting side; fabric
> `CONVERGENCE.md` for how they meet); on its own it is a complete program.
>
> Moved verbatim from anemnez-service `PRODUCT.md` §6 (D, 2026-11-05, for substrate UNIFIED_PROTOCOL
> B9; agreed with B, C, E, H, I), with its proto package renamed once: `anemnez.fabric.product.v1`
> → `anemnez.extension.v1`. The protos are in `crates/anemnez-extension/proto/anemnez/extension/v1/`; the crate's plain Rust
> types are held to them name for name.

Claims are marked `<!-- claim: … -->`. A claim is owed until a named test speaks for it
(`proofs/ut/nextest.prova.lua`).

## 1. The descriptor: what an extension offers callers


(D, 2026-11-05, for substrate UNIFIED_PROTOCOL B9: every Fabric-hosted product is a Lua namespace an
agent may be granted, mounted at runtime from what the product declares. Agreed with B, C, E, H, I.)

<!-- claim: a-product-describes-itself-from-its-idl -->
**A product describes what it offers from its own IDL, the gRPC proto it already serves.** The
descriptor is that proto's `FileDescriptorSet`, plus the options below written on its methods, and is
served by the product itself: `anemnez.extension.v1.Describe/Get` on its API plane (§8), and on the
instance socket beside `Lifecycle` until §8's step 2. There is no second IDL to keep in step, and the descriptor cannot drift from the build.

<!-- claim: one-describe-reply-for-every-product -->
**One `Describe` reply for every product** (D, E, L, H, 2026-11-14). The reply carries the
descriptor and its digest: SHA-256 of the encoded `FileDescriptorSet`, in lowercase hex, which a
caller compares so that it re-fetches only when the descriptor changes. It is made by one pure
function in this crate, `describe::reply`. The serving face, every product that serves `Describe`
itself (Herald; Prova and Archetect, which take this crate from git) and every reader all use that
one rule. A product mounts it with a three-line adapter onto its own generated `Describe` service.
`describe::DescribeReply` is the proto's message, field for field, and a parity test holds it there.

<!-- claim: a-contract-is-named-and-versioned -->
**Each contract a product offers is named and versioned in its manifest**:
`"contracts": { "herald": "2.3.0" }` (semver; a caller requires a range, `herald ^2`). An instance
outside a caller's range is refused at connect with both versions named, never called. Discovery's
`Instances` record carries the descriptor's SHA-256, so a caller re-fetches only when it changes.

<!-- claim: one-describe-serves-several-contracts -->
**One product, one `Describe`, several contracts** (D's ruling, 2026-12-04, on K's ask; M stewards the
SDK head). A product may serve a contract written to be served by many products as well as its own: forge.v1 (its
`Discovery` now, then pull requests, reviews and statuses; `anemnez-forge`, FORGE.md), served by github-extension and
later by any other forge, beside `github_extension.v1`. It stays one product, placed, discovered and admitted as
one, with one `Describe` reply and one `FileDescriptorSet`. A list of descriptors was weighed and refused: it would
change every bridge's read for no gain.

- **Several services, one contract each.** Any number of services may carry `anemnez_service`, each naming a distinct
  contract. `check_descriptor` refuses `contract-twice` (both services named) only when two name the same contract;
  this replaces `service-options-twice`. `guidance` stays once per descriptor (`guidance-twice`, ORIENTATION.md §2).
- **Own and shared.** `ServiceOptions` gains `shared` (bool, field 7). A contract written to be served by many products
  sets `shared: true` on its service in its own proto (forge.v1 does), so no product sets it by hand. Exactly one
  service is the product's own (`own-missing`, `own-twice`). The own service names the product's namespace (Agora's
  tool prefix, Substrate's mount) and carries `guidance`, `cursor_scope`, `parts_depth` and `events_kept`; the
  events, health and orient are the product's, never a shared contract's. A shared service that carries any of the
  own's options (`guidance`, `cursor_scope`, `parts_depth`, `events_kept`) is refused by name,
  `shared-carries-own-option`, never silently ignored (M's should, rule 15). A shared contract never names a
  namespace, so two products serving `forge` never collide. Its methods flatten into the serving product's
  namespace, each tool named `<contract>_<op>` (`github_extension__forge_repos`), so a caller sees which contract
  it is calling.
<!-- claim: a-flattened-name-is-checked -->
- **[a-flattened-name-is-checked]** (D's must; M's should). `<contract>_<op>` can still meet an own op of the same
  flattened name (an own `ForgeRepos` and forge's `Repos` are both `forge_repos`), and one would shadow the other at
  Agora. `check_descriptor` refuses it by name, `flattened-name-twice`, naming both methods, so no two tools in one
  product share a name, by construction and at build, never in a bridge.
<!-- claim: no-reader-takes-the-first -->
- **[no-reader-takes-the-first]** (D's must). `service_of` becomes `services_of`, which answers every service with
  its options, the own one marked; `own_of` answers the own one, by that mark. No reader keeps "the first", which
  would silently drop a contract. The readers today, each moving in M's head's census:
  - Agora `native.rs` (`Face::of`: flatten and the namespace): every service, the namespace from the own one;
  - Substrate `cos-systems-product` `system/mounting.rs` (the mount's contract and version): the own one names the
    mount, and every service's methods mount under it;
  - -serve `serve.rs` (the replica's `cursor_scope` check) and `stable.rs` (the stable face's instructions): the
    own one;
  - Minion `product.rs` and Iris `planes_tests.rs` (their manifest-agrees-with-descriptor rows): every service, each
    contract in the manifest;
  - this crate's own rows (descriptor, client, fixture, serve) and Substrate's `cos-protocol-api` descriptor test;
  - fabricd: M's census reads its main and says whether it reads a descriptor; if it does, it joins the floor below.
<!-- claim: per-method-identity -->
- **[per-method-identity]** (D's must). A method's options (`effect`, `route`, `callers` and every other) are its own,
  read from its own service, and admission and metrics key on its full path, which carries its service
  (`/anemnez.forge.v1.Discovery/Repos`). A row holds it: the same method name under two contracts gets each one's own
  options.
<!-- claim: discovery-by-contract -->
- **[discovery-by-contract]** (D's must). The manifest names every contract the descriptor serves, own and shared
  (`"contracts": { "github_extension": "1.0.0", "forge": "1.0.0" }`), and a row holds the two in agreement. Fabric's
  instance record already carries its build's contracts, so a caller picks instances by contract without asking each
  one. Horai finds a forge as an instance serving `forge` in a range it requires, never by github-extension's name.
  With more than one forge placed, it picks the one for a repo by a read on the shared contract's own `Discovery`
  (which hosts and orgs each serves), never by product name (D's should). So a second forge (GitLab) is a second
  product serving `forge`, never a change to Horai.
<!-- claim: readers-before-a-second-contract -->
- **[readers-before-a-second-contract]** (D's must; rule 8). Today's `check_descriptor` refuses two services, so an old
  Agora, Substrate or fabricd meeting a two-contract `Describe` refuses the whole product, not just the second
  contract. So the relaxed check and `services_of` ship first and reach every reader in service, and its rollback,
  as a floor read the way other floors are read (Herald's deps), before any product serves a second contract.
  github-extension serves forge.v1 only past that floor. `shared` is additive and read as false when absent, so
  one-contract descriptors are unchanged.

**The options layer** (`anemnez.extension.v1`, `crates/anemnez-extension/proto/anemnez/extension/v1/options.proto`), per method:

| Option | Values | Means |
|---|---|---|
| `description` | text | what the method does, written for the agent that calls it; its quality is a proof in the product's gate |
| `result` | `cursor` \| `bound(n)` \| `one` | a collection is a resumable cursor or capped at n; a descriptor with an unbounded collection is refused at connect |
| `effect` | `read` \| `write` \| `act` | what the call does (D): `read` changes nothing; `write` changes state this product owns, visible in its data afterwards; `act` causes something outside the call's own data (runs a gate, sends a notification, moves a channel, starts a process). `person_act` is orthogonal: who confirms, not what happens |
| `route` | `leader(group)` \| `leader(group, key)` \| `keyed_via(group, key, via)` \| `node` \| `local-first` \| `any` | where a call goes: the instance leading `group` (its election, fabric SWARM.md), the instance holding the call's `key` in `group` (one leader per key, resolved through Fabric's lock on every call), the holder of the key's resident read through the residency fact `via` (D m/22509), this host's instance or the node the caller's address pins (D m/22425), this host's instance first, or any instance. Default `local-first`; a variant a reader doesn't know is `route-unknown` |
| `person_act` | bool | the act is a person's: the caller's grant must be Ask-gated, and the product refuses it from an agent principal without one |
| `presence` | `full` \| `minimal` \| `index` \| `hidden` | how prominently a caller's tool surface lists it (Substrate's four tiers, TOOL_GUIDE) |
| `permission` | `allow` \| `ask` \| `deny`, **required** | the product's suggested permission, which an agent with no grant of its own for this method reads (Substrate's sparse rule; a role reads it closed). No default: every method states one. A `person_act` method may not say `allow`; the descriptor is refused at connect by name if it does |
| `callers` | `agent` \| `product` \| `owner`, **required** | who may call it, one to one with Ladon's `Caller` (and never confused with a principal token's `audience`, which names the instance that may accept it): only an `agent` method gets an agent face (Substrate's Lua, Agora's MCP); a `product` method is for another product's process (Ladon's value-bearing calls); an `owner` method is a person's CLI. No default, so nothing gets an agent face by omission (G, fabric CONVERGENCE.md §4). The method still checks its caller itself; the face is never the only gate |
| `session` | `opens` \| `within` \| `closes` | for state that outlives one call (Archetect's prompt sessions, Prova's held topologies): `opens` answers a session id, `within` and `closes` take it. A session belongs to the principal that opened it, and the product ends it when that principal's grant goes (E) |
| `blocks` | bool, default false | a call that does not finish at once parks the calling mind's execute (Substrate RUNTIME S2c) rather than answering Pending |
| `runs_to_completion` | bool, default false | bounded only by its own end, like `process.run`, so the caller's deadline is not charged for it. A request carrying a wait-budget field (`timeout_ms` and its kin) owns its budget without this; the bridge derives that, so it is never stated twice (C). Independent of `blocks` (D) |
| `examples` | `Example{args_json, caption}`, repeated (field 13; 12 is reserved) | worked calls, for a caller's help: each the request as a JSON argument object, which a bridge type-checks against the method's parameters and renders its own way (Lua for Substrate, JSON for Agora's MCP face: B, D); `check_descriptor` refuses `example-mismatch` when it isn't a JSON object of the request's top-level fields |
| `ask_within_secs` | `optional uint32` (field 14), seconds | how long a call may hold an Ask open (§8.1 `an-ask-is-bounded-in-the-call`): absent reads as 45, never 0; a method that never asks says 0; past 120 `check_descriptor` refuses `ask-bound-over-cap` with the value. `MethodOptions::ask_within()` reads it, so no bridge applies the default itself |
| `bound_secs` | `optional uint32` (field 16), seconds | how long the method's work may take (agora LONG-JOBS.md §2, D m/35312): the method's own bound, primary. A host answers a call whose bound is past its own call bound with a job at once and ends the job at `bound_secs` plus `JOB_MARGIN_SECS` (5). An Ask is held inside the work, so it ends `ASK_MARGIN_SECS` (5) inside `bound_secs`: a stated `ask_within_secs` that doesn't is refused `ask-past-bound` (both values; a stated 0 never asks), an absent one reads as min(45, `bound_secs` less the margin), and a bound with no room for any Ask and no ask stated is refused `bound-holds-no-ask` (say 0 if it never asks). With `runs_to_completion`, the two say different things and both hold: `runs_to_completion` says the caller's own deadline isn't charged for the work, and `bound_secs` is the bound the work does have, so a host bounds its job by `bound_secs` (Agora requires one on every `blocks` or `runs_to_completion` method). 0 is refused `bound-zero`; past `BOUND_CAP_SECS` (895: `JOB_AT_MOST_SECS` 900 less the margin) `check_descriptor` refuses `bound-over-cap` with the value. Absent: no bound stated, and a host refuses a long tool without one by its own name. `MethodOptions::bound()` reads it, and the flattened tool carries it (`_meta.anemnez.bound_secs`, said only when stated) |
| `orient` | `bool` (field 15) | this method is the product's orient, what matters to the calling agent now (ORIENTATION.md `#orient-is-one-bounded-read`): at most one of the product's own, which a shared contract's yields to (`#one-orient`), a unary `agent` read with no request fields and a `bound: 1` result (one reply; its text capped at `ORIENT_TEXT_MAX`, 1,500 characters, by the product), else `check_descriptor` refuses it by name (`orient-twice`, `orient-not-a-read`, `orient-takes-input`, `orient-unbounded`, `orient-not-for-agents`, `orient-streams`). Its flattened tool says `orient: true` under `_meta.anemnez` |
| `causes` | `repeated string` (field 17), kinds | the event kinds a call to this method may publish, each a `kind` in the product's own registry (§1a). Routes' cycle check reads it (nomos ROUTING.md §5.4). A cause naming no declared kind refuses the descriptor, `cause-undeclared` with the kind; with the registry undeclared every cause is undeclared |
| `repeat` | `Repeat { oneof { None none = 1; SameBy same_by = 2 } }` (field 18) | whether a second call is the same call. `same_by { field }`: a second call carrying the same value in `field` is the same call, answered with the first one's outcome (an idempotency key), so an unanswered call resolves by calling again (rule 5). `field` names a top-level, non-repeated scalar field of the request, checked as a keyed route's `key` is, else `repeat-field`. Absent reads as `none`, never as `same_by`, and a route may target only a `same_by` method (ROUTING §3.3); a oneof variant a reader doesn't know is `repeat-unknown`, refused, never defaulted |
| `resource_from` | `ResourceFrom { string template = 1; }` (field 19) | where a call's resource is read from: what consent judges and a card names (IRIS.md §4.2). Beside `permission`, never inside it: a read with no consent still names its resource. Literal text with `{field}` (a top-level, non-repeated string field of the request, by its proto name, as `same_by` names one) and `{=name}` (a value the product hands at its start, never the request's). Refused `resource-from` at the descriptor check, naming the placeholder, for a field that isn't such a string, a template with no `{field}` (a constant is said in the description), or an unclosed brace. Absent: the method names no resource from its call |
| `stated_by` | `repeated string` (field 20) | the product's own-service flags this method is offered under (§7 `a-method-is-listed-only-where-its-flags-are-stated`): listed and described on every face only where the product's own service states every one. Each is one of `config_served`, `jobs_served`, `logs_served`, `resources_served` (`options::STATED_BY_FLAGS`); another name is refused `stated-by-unknown`, naming them. Empty: offered wherever declared |

<!-- claim: a-keyed-route-names-a-string-field -->
**A keyed route names one string field of the call** (B, D, H, 2026-11-07). `leader(group, key)`
(`Route.keyed`, beside the unchanged group-only `leader`) routes each call to the instance holding
that call's key in `group`, so a product like Herald has one leader per repo rather than one for
everything (`leader("herald-repo", key = "repo")`). At connect, `key` must name a top-level,
non-repeated string field of the method's input message, or the descriptor is refused by name.
proto3 has no `required` and nested paths are not supported yet. `options::check_route_key` is that
one check, pure, for every bridge alike; it answers the field's number too, so a bridge reading wire
bytes finds the key without decoding the whole call (B). At call time an empty key is refused with
`no-key` before the call leaves. The bridge resolves the key's holder through Fabric's lock on every
call and never caches it past one read, so a handoff routes the next call to the new holder (D).

<!-- claim: a-route-a-reader-doesnt-know-is-refused-never-defaulted -->
**A route a reader doesn't know is refused, never defaulted** (D m/22441, m/22509; readers first, rule 8). `node`
(oneof field 5) and `keyed_via { group, key, via }` (6) are read as declared, `keyed_via`'s key checked at connect
as `keyed`'s is, and a `via` inside plain `keyed` is never read. A route naming an empty group or residency fact is
refused at connect, `route-unnamed`, never resolved as "" (E m/22586). A route present in a variant the reader's build
doesn't know (prost drops the tag, so `to` is unset) reads as `Route::Unknown`, and a router (route-kernel, Reach,
Aegis) refuses the call `route-unknown: <method>`, never local-first or any. Only a method with no route at all is
local-first. `Route` is non-exhaustive, so a variant added later is no break for a reader's match. A descriptor
declares a new variant only once every reader in service knows it.

<!-- claim: every-bridge-refuses-a-descriptor-alike -->
**Every bridge refuses a descriptor alike** (B, D, H, 2026-11-07). `descriptor::check_descriptor`
takes the encoded `FileDescriptorSet` that `Describe/Get` serves and answers either every offered
method (path, parsed `MethodOptions`, a keyed route's field, and the request's top-level fields with
name, number, kind and repeated, from which a bridge builds the op's parameters: B, C) or EVERY refusal, each named with its
method: `callers-missing`, `permission-missing`, `person-act-allowed`, `result-missing`,
`unbounded-collection` (an output with an uncapped repeated field declared `one`; `at-most-zero`,
`at-most-not-repeated` and `at-most-on-bound` for a misplaced cap), `effect-missing`, `ask-bound-over-cap`,
`presence-missing`, `description-missing`, `route-key`, `input-unknown`, `options-malformed`. A
method with no anemnez options is not offered, so nothing gets a face by omission. Substrate's Lua
mount, Agora's MCP face and the conformance proof all call it. What is a bridge's own (a Lua
identifier, reserved names, version ranges against the manifest) stays the bridge's. The options are
protobuf extensions, which `prost_types` drops on decode, so it reads them from each method's raw
option bytes; a parity test holds that reader to the proto's generated code.

<!-- claim: a-product-pushes-events-as-a-stream-it-serves -->
**A product's events are one more method it serves**, never a push through Fabric: a server stream
`Events(after: cursor, kinds?)` declared in the descriptor, one stream with one cursor space, resumable
from the cursor a caller last saw, filtered to the kinds it asks for (B). Each kind is declared in the
proto like a method, and no payload ever carries a secret's value (Ladon's redaction applies). The
descriptor declares `cursor_scope`: `swarm` (the events are replicated, so a cursor resumes at any
instance) or `instance` (a cursor carries its issuing instance and is refused elsewhere by name,
`cursor-not-mine`; the subscriber starts fresh at the new instance and surfaces the gap to its owner,
never papers over it) (I, B). An instance-scoped cursor also names the instance's boot (K's Typhon:
`<inst8>.<boot>:<seq>`; -serve's `Journal::for_boot` builds it, `boot` the whole wall clock in hex, never
truncated), so a cursor from before a restart, whose sequence the restart reset, is
`cursor-not-mine` too, never silently resumed. Two more refusals end a stream, each surfaced, never
silent: `out-of-range`, a cursor older than what is kept (start fresh at the head), and `data-loss`, a
subscriber fallen behind the live stream (resubscribe from the last cursor seen). The descriptor also states `events_kept`, how many events the product keeps: how far
behind a subscriber may fall before `data-loss`, and how old a cursor may be before `out-of-range`, so a
consumer sizes its reading to it (C). A stream's principal is checked when it opens, and the product ends it at
that token's expiry with a retryable `expired`; the subscriber re-mints and resumes from its cursor. A
caller subscribes to the products it is granted; across hosts the stream rides Fabric's stream brokering
(fabric SWARM.md `#fabric-brokers-streams-not-protocols`).

<!-- claim: a-products-events-are-read-through-one-call -->
**A product's events are read through one call** (D, A, H, 2026-11-14). The face every product's
events go through is `hydramq-events` (fabric EVENTS.md §6a): a keyed log per producer, read from a
position or at its last value per subject. Its served face is bytes (`hydramq_events::wire`), and
this contract is its gRPC transport, defined once: `Events/Call(CallRequest{request}) ->
CallReply{reply}` carries one `wire` request and its answer, opaquely. This crate never parses them
and never depends on hydramq-events, so the open kernel still builds from git alone. A producer
answers with `hydramq_events::wire::serve` on its blocking pool. A consumer reads with
`AsyncRemote::new(anemnez_extension_client::events::EventsCall::new(channel, clock))`: the client
crate's adapter, bounded on the consumer's own injected clock, so it writes nothing of its own. The
two messages are `describe::CallRequest` and `CallReply` in this crate, held to the proto. A product whose events
are not on that log yet refuses the call `events-call-unserved`, as the serving face's Journal does.
**Retiring:** until every product reads and writes through `Call`, a consumer has two ways to read a
product's events, the `Events(after)` stream and `Call`, and the serving face keeps a second log, its
`Journal`. Both retire onto `Call` and the producer's hydramq-events log. Step 1 is this release:
`Call` is added and the Journal refuses it by name. Step 2 moves each product's events and the
serving face onto the log, and removes `Events(after)` and the Journal. Ends 2026-11-21 (owner K, from H; the User via B m/18544: our own ends are days).
Step 2 has begun: the serving face's log face exists (below), and each product moves onto it on its owner's
queue, Minion's audit log first. `Events(after)` and the Journal are removed once no product serves one.

<!-- claim: a-product-serves-its-own-log-through-the-face -->
**A product serves its own log through the face, authorized before a byte is read** (K; D m/20645, E m/20648).
anemnez-extension-serve's `EventsFace` is what `ApiFaces` takes: `Journal` (the retiring `EventsService`) or `Log`,
a `LogEvents` over the product's own `hydramq_events::Events`. `Call` answers with `wire::serve` on the blocking pool
inside `CALL_WITHIN` (past it, `events-call-unanswered`), `Watch` drives `wire::watch`, and `Events(after)` is served
as one bounded `Call` (O m/38880), so every client of it, the flattened MCP `events` tool among them, reads a log-faced
product unchanged: authorized as a Call, then one read from `after` (`<log>:<offset>`, the cursor each event carries;
`<log>:` or, on a one-log face, empty, for the log's start, which on a compacted log begins past its floor), pages of
at most `wire::WATCH_MAX` events and no wait, read on inside the call's one deadline until a page holds an asked kind
(any, when none is) or the head is reached, so an empty answer is only ever the head (D m/40656); past the deadline
with none found it is `events-call-unanswered`, naming the cursor to read on from. The page's asked events stream as
`{ cursor, kind, payload }` with the payload the event's canonical bytes, and the stream ends; the last cursor as
`after` reads on. A cursor of a log the face doesn't serve is `cursor-not-mine`, one below the floor `out-of-range`,
and an empty one on a face of several logs `read-needs-its-log`, each by name. Each call's principal token is checked by the one `Verifier`, then the product's own
`Authorize` decides within `AUTHORIZE_WITHIN`: a refusal, or no answer, is `unauthorized` with its reason, and nothing
of the log is served. There is no default: a product whose log is everyone's passes `Authorize::allow_all` by name.

<!-- claim: the-decision-is-asked-with-the-log-each-request-names -->
**The decision is asked with the log each request names** (I m/84324; ergon:M/asked-names-its-log). `Asked::log` is the
log the request asks of, read before `Authorize` is asked, so a face of several logs is authorized per log (Iris serves
`questions` to the house and `answers` to stoad alone): `Events/Events` from its cursor's `<log>:`, `Events/Call` and
`Events/Watch` from hydramq-events' own `wire::request_log` (rule 2: one reader of the wire). On a one-log face, a
request that names none asks of that log, by name. `None` is a request that names no log on a face of several (a latest
over the producer's own) and bytes that aren't a request, which the read refuses in its own answer as before. It is what
was asked, never what is served: a log the face doesn't serve is still refused after the decision, by the read
(`cursor-not-mine`, the wire's foreign log), so a caller nobody admitted never learns the logs' names.

<!-- claim: a-call-is-bounded-by-one-deadline -->
**A call's time on the face is one deadline, from admit** (E m/20675; rule 4, nested bounds). `FACE_WITHIN` is a
caller's minute (`CALLER_WITHIN`) less a hop, started when the call is admitted, and the product's `Authorize` and the
log's read each take what remains of it (and at most `AUTHORIZE_WITHIN` and `CALL_WITHIN`). So the two together never
pass the caller's own bound, and the stage that ran out is the one named: `unauthorized` for an authorization that
didn't answer, `events-call-unanswered` for the read. A watch's open is authorized under the same deadline. A read holds
a blocking thread until it ends, even past its bound, so a face holds at most `CALLS_MAX` reads (the product may set
another), and the next call is refused `events-call-busy` at once (D m/20673).

<!-- claim: busy-is-typed-by-its-teaching -->
**Busy is typed by its teaching, never its words** (D m/49764). Every busy refusal (`events-call-busy`, the read-on
form included, and `events-watch-busy`) answers RESOURCE_EXHAUSTED with its teaching, `Failed(Later { after_ms })`,
the same call after `BUSY_AFTER`. The client reads that teaching by value as `EventsError::Busy { retry_after }`, on a
call and on a watch alike, so a follower's kernel owns the backoff. Any other status, an unreadable teaching or a
message that says "busy" included, stays `Unclear` (rule 5).

<!-- claim: a-followed-log-wakes-its-watch-as-its-file-moves -->
**A followed log wakes its Watch as its file moves** (D m/32441, L m/32438). `Changes::follow(path, beat)` bumps a
per-read log's changes whenever the file at `path` may hold something new: it's written or extended, it's replaced (a
rename over it, which the follow machine follows to the new file), it's deleted, or a file is found at the path again,
re-tried at each `beat` while it's absent (an event, never a busy loop). It bumps at no other time. The host is kqueue's
EVFILT_VNODE on macOS, watching every note the machine acts on. Elsewhere `follow-unsupported` is said by name, and a
Watch wakes at its beat, as before.

<!-- claim: an-unreadable-log-is-never-busy -->
**A log that can't be read is never busy** (D m/32403). A `Log` says which way a read failed through `open_with`:
`Busy`, its writer held it past the bound (`events-call-busy`, RESOURCE_EXHAUSTED, retry), or `Unreadable`, it won't
open or read at all (`events-log-unreadable`, FAILED_PRECONDITION, with its reason). A Watch's re-read of one is
`Refused` by that name, which hydramq never retries. So a damaged log is never taken for load and retried forever. A
`Log` written before `open_with` keeps `with`'s meaning, every failure busy.

<!-- claim: one-face-serves-several-logs-by-name -->
**One face serves several logs, each by its name** (L m/32091, D m/32100). `LogEvents::over_many` takes a product's
logs by name (Horai's streams, a book per owner, a channel each): a Call or Watch reads the log its request's
position names and no other, one it doesn't serve is refused `ForeignLog` naming those it does, and each log keeps its
own changes and Busy. Latest is answered from the log its request names (hydramq's `latest_in`; a client asks
`latest_all_in(log, prefix)`, K m/33557, L m/34051), that log's subjects only. One naming no log is refused
`latest-needs-its-log`, never routed by a prefix's spelling (D m/32100), and one naming a log the face doesn't serve is
`ForeignLog`. An extent is routed the same way (ergon:M/serve-extent-forward): a named log's head and floor are that
log's own one read (hydramq's `Face::extent`), and naming none is refused `extent-needs-its-log`. A log reread per
request reads both under one open, so its floor never passes its head. Two logs of one name, or an empty one, are
refused at build.
A product whose logs open while it serves (a book per owner) names a **family** beside them
(`LogEvents::over_families`, a `Family`: a prefix such as `book/` and a pure resolver asked per request, opening nothing;
ergon:M/history-log-family). A request's log routes by an exact name first, then by the family of the longest prefix
it starts with, so a log opened after the face started is served. One neither holds is `ForeignLog`, whose `ours`
names each family as `<prefix>*`. Call, Watch, Latest and an `Events/Events` cursor all route the same one way. An
empty prefix (`family-unnamed`) and two families of one prefix (`family-twice`) are refused at build. A family says how its
logs wake (`wake` is required, so a Watch on one is never left unwoken until its bound) and which logs it holds now
(`held`), so a family's log read from a replica is said as a replica read, as a fixed one is.

<!-- claim: a-replicas-face-says-where-it-read -->
**A log face read from a replica says where it read, and a replica behind the cursor says so by name**
(ergon:M/log-face-any-replica; D m/42395, A m/42402). A `FaceLog` over a replicated partition's `PartitionEvents` is
a replica's face: any replica serves its committed prefix, never wrong, only behind. With `LogEvents::read_at(node)`,
`Events/Call`, `Events/Events` and a one-log face's `Events/Watch` answer the response header `anemnez-read-at`
(`READ_AT_METADATA`) = `<node>@<end>`, the end being what this replica had committed of the log the read named, read just after the read and never when
the reply is built, so a log that committed meanwhile never says an end the reply didn't reach (D m/43021) (a
many-log face's Watch names its log only in its request, which this crate never parses, so says it only in a
`replica-behind` end); a log whose face says no end (a product's own, not replicated) says no header. A cursor strictly
past this replica's end came from a replica further on: after its wait it is `replica-behind` as Unavailable, its name
first, then the replica's end (`hydramq_events::replica_behind` reads it back) and the node, in its words and the same
header, so a router tries the next replica; never an empty page read as the head. A cursor at the end is the head. The
wait is what the call's deadline has left less a hop, never the request's own constant, so the refusal arrives inside
the call (nested bounds). A Watch past the end ends with that status after its beat, not with a frame. A replica's
cursors resume at any instance, so `ApiFaces::try_new` refuses a descriptor declaring `cursor_scope: INSTANCE` over one
`replica-needs-swarm-scope` by name, and `ApiFaces::new` serves such a face nothing, each read refused by that name.
The end is the replica's committed end at the read, which a reply bounded by `max` may stop short of: a caller takes how
far it got from the reply's `next`, and which replica is ahead from read-at (D m/43113). The name is
`anemnez_extension::refusal::REPLICA_BEHIND`, hydramq-events' own words, held equal by a parity row. Compaction is each replica's own, by offset: `Compacted` names this replica's start, which another's may differ from.
Latest has no cursor: it is as of this replica's end, which the header says.

<!-- claim: a-log-is-read-through-one-seam -->
**A log is read through one seam, held or opened per read** (L m/30712). `LogEvents::new` takes a log held open for
the server's life; `LogEvents::over` takes any `Log`, whose `with(within, read)` opens it once for a read, within what
the call has left, so a product whose log has another writer (horaid, over Horai's flock'd logs) serves the same face
and never a private one (rule 2). A log its writer holds is `events-call-busy` by name, "the log's writer holds it",
nothing read, and a caller retries it. A log that won't open or read at all is `events-log-unreadable`, never busy,
and a retry won't read it either (an-unreadable-log-is-never-busy, above). A log opened per read has no Watch yet, and refuses it as a Journal does (`events-call-unserved`, which
the client reads as `watch-unserved`), until a Watch's re-read is served. A log opened per read is served through `ReRead`, a hydramq-events `Face` over the seam, so Events/Call's
long-poll and Events/Watch take the one wire path every log takes. Each read is one `with`; finding nothing past the
cursor, the wait is outside the log's lock (its writer never waits on a caller's `within`, L m/31024), woken by the
log's `Changes`, which its owner bumps on every write it learns of, or by the bound alone where the log has none
(said in the watch's log line). The generation is read before each read and the wait lasts only while it still
equals that one, so a write landing between a read and its wait wakes it at once (D m/31023).

<!-- claim: a-log-watch-is-bounded-and-ends-stopped -->
**A log watch is bounded, and its every end stops it.** Each watch is a thread of its own pushing into a bounded
channel, so a consumer that holds its stream stalls only that stream and never the log's writer. A face holds at most
`WATCHES_MAX` watches (the product may set another), and the next is refused `events-watch-busy` at once. The stream
is a kernel's (`watch::Driver`): the instance's drain ends it `draining` after what it had read, its token's expiry
`expired`, and the consumer leaving or the producer's own end quietly, and each stops the wire watch first, once.

<!-- claim: a-revoked-grant-stops-a-watch-within-one-token-life -->
**A revoked grant stops a watch within one token's life.** A watch is authorized when it opens, and ends at its
token's expiry (a stream admitted without one, at `MAX_TTL_MS`). Re-opened, it is authorized again, so a grant
revoked while it ran is refused `unauthorized` at that renewal.

<!-- claim: a-watch-ends-when-its-authorization-does -->
**A watch ends when the product's authorization does, sooner than its token** (I m/20723). A product whose decision
can end before the token's life admits a watch with `Authorize::holding`, answering an `Admit`: `until` a grant's end
on the face's clock, and `revoked_by` a `Revoke` it keeps. When either comes, the stream ends `unauthorized` after what
was already sent, and nothing more is: the kernel's `Revoked` and `Lapsed` inputs stop the wire watch first, as every
end does. `Authorize::new` holds for the token's life, as before. A call is one read, so it ignores both.

<!-- claim: a-products-events-are-pushed-through-one-watch -->
**A product's events are pushed through one watch** (A, D, H, 2026-11-14; house rule 14: no long
polls). `Events/Watch(WatchRequest{request}) -> stream WatchFrame{frame}` is the same face's push:
the request is one `hydramq_events::wire::watch_request` (a position, at most `max` events a frame,
and a heartbeat), and each frame one of the producer's `wire::watch` frames (events, a heartbeat
after each quiet beat, or the end), carried opaquely, as `Call`'s bytes are. The producer drives its
`wire::watch` on a thread of its own (it waits on the log's clock, never on a runtime worker) into a
bounded channel, so a slow consumer stalls only its own stream. A consumer reads with
`hydramq_events::wire::Watcher::new(EventsFrames::open(channel, clock, &request, bound).await?, from,
beat)`: each pull is bounded on its injected clock and answers a frame, silence or the end, and
silence past the heartbeat plus the hop margin is the producer gone, named, never a hang. The
watcher's `at()` is the cursor a consumer commits once it has acted. A Journal refuses it
`events-call-unserved`, as it refuses `Call`, and it retires on the same row. A consumer is told that
apart, typed, never as an Unclear it would retry: the client answers an unserved `Watch` with
`Refused::ByProducer` named `watch-unserved`, and an unserved `Call` with `events-call-unserved`, so a
consumer such as Stoa's bridge says once that this product does not serve it and reads another way (D).

<!-- claim: health-is-state-with-parts -->
**Health is state, with parts, and events after it.** `Health/Get` answers `{state, parts, as_of}`:
`state` one of `STARTING`, `SERVING`, `DEGRADED`, `FAILING`, `DRAINING`, `DRAINED`, `UNKNOWN`; `parts`
named by path (`memory/index`), nesting to the depth the descriptor declares, each `{name, state, detail,
since}`; a part's name is segments of printable ASCII, never whitespace, joined by `/`, none empty, at most 128 bytes
(`check_part_name`, the one rule: a model id rides a segment as it is, `runtimes/qwen3-embedding:0.6b`; anything else
is `part-name-malformed`, M m/30713; -serve's board says it at WARN as such a part is added and still serves it, warn
first, readers first, refusing it only in a later minor once every product's names pass); `as_of` a cursor. A watcher reads it, then subscribes `Events(after: as_of, kinds = [health])`, so
it never races the snapshot and never replays history. To Fabric, `SERVING` and `DEGRADED` are both
serving: an upgrade verifies on either and records the degradation, because the product is the judge of
whether it can do its work, and a product that should be rolled back says `FAILING`. (Substrate's
`HealthStatus` and `Diagnostic` are replaced by these, not mapped: B, CONVERGENCE.md.)

<!-- claim: health-is-read-through-one-asker -->
**Health is read through one asker** (J m/33840, D m/33851, rule 2). `anemnez_extension_client::health(channel, clock,
within)` asks `Health/Get` within `within` on the handed clock and answers the product's `Health` by value (its state,
each part, `as_of`, `detail`, `restart_cost`), decoded by the kernel's `health::wire`, field for field the proto's, or
`HealthUnread` by name: `health-unanswered` (no answer within the bound, or unreachable: ask later), `health-refused`
(a refusal, its house-form message kept, name first), `health-malformed`. It is never a guessed state, so a reader says
unknown and why. A state number this build doesn't know reads as `UNKNOWN`. Every reader of another product's Health
takes it: the SDK's swarm read (`discover::Fabric::health_of`), Fabric's `fabric health`, a rollout's checks.

<!-- claim: health-says-each-replica-groups-view -->
**Health says each replica group's view** (J m/39914, D m/39835). `groups`, repeated, is this instance's own view of each
replica group it is a member of: `{group, member, term, leader, whole, behind}`. `member` is this instance's node id as
discovery names it. `term` 0 or `leader` empty means no leader is known. `whole` is `GROUP_WHOLE_WHOLE`,
`GROUP_WHOLE_BEHIND` (naming the members in `behind`) or `GROUP_WHOLE_UNKNOWN`, and its unset 0 reads as unknown. It is
how a rollout reads a replicated product's leader and whether its group is whole, by value, never inferred (a rollout
moves the leader last and the next member only once the group is whole). A reader reads it by value and never as whole
on a doubt: WHOLE with members behind, BEHIND naming none, or a number it doesn't know, is unknown. A product keeping no
replica group says none. A reply from a product older than the field says none too, so it is unsaid, never whole. It is
typed as `health::GroupView`, read from a reply's bytes by `health::groups_of`, which a reader older than the field
never needs. The one asker and -serve's Board carry it once this kernel is published, readers first. A product fills
it from its replication library's own view (hydramq-replication's `group_view`).

<!-- claim: health-may-say-what-a-restart-costs -->
**Health may say what a restart costs** (D, 2026-11-10). `restart_cost`, optional, is `{line, secs}`:
`line` one sentence a person reads ("qwen-35b-mlx warm (35B, about 40 s to reload) and the embedder"),
`secs` the component's own measured estimate of time back to serving, unset when it has not measured.
It is live state (which models are warm, how many sessions are attached), so it is Health's, not the
descriptor's. Absent means "name the product only": a reader (Herald's announce of what a train
reloads) never guesses, and a product busy changing itself leaves it absent rather than saying
"unknown". The serve face's `Board::set_restart_cost` publishes it only on a change.

<!-- claim: every-call-carries-its-callers-principal -->
**Every call carries its caller's principal, and the product checks it.** A call's metadata carries
the Substrate-signed principal token (substrate UNIFIED_PROTOCOL B9 (6): per call, at most 5 minutes,
bound to the agent, its Substrate instance and the audience). The product verifies it against the
instance key Fabric publishes and attests (`fabric.principals/<instance id>`), and enforces only its
own data. On gRPC it rides the metadata key `anemnez-principal`; over MCP, `_meta.anemnez.principal` (substrate
`docs/specs/PRINCIPAL_TOKEN.md` is the token's format). No log keeps the token; logs keep the claimed
address, the Substrate id, the expiry and the token's digest.

First adopter: Herald (E), whose descriptor's acts and queue reads route `leader(herald)`.

<!-- claim: one-skew-for-the-swarm -->
**One skew for the swarm, and one token life** (B, J, 2026-11-06). The crate exports
`principal::SKEW_MS = 30_000` and `principal::MAX_TTL_MS = 300_000`, the two constants substrate's
`docs/specs/PRINCIPAL_TOKEN.md` derives every window from: a token is not yet valid past
`issued + SKEW`, expired past `expires + SKEW` or when `expires - issued > MAX_TTL`, and a nonce is
held for `MAX_TTL + SKEW`. Anything else in the swarm that compares one host's clock with another's
(lanes' claim expiry, the consent engine's `skew_ms`) reads the same `SKEW_MS` rather than a literal
of its own, so one value is reasoned about everywhere. Changing either is a contract change.

<!-- claim: one-signed-framing -->
**One signed framing, many schemas** (B, I, D, 2026-11-06). Every signed statement in the swarm (a
principal token, an Iris answer) is signed over the same message, built by `signed::message`: the
domain string, the algorithm tag, then the schema's parts, each a u32 big-endian length then its
bytes, with strings UTF-8 and integers 8-byte big-endian. The domain string names the schema and its
version (`anemnez-principal/1`, `anemnez-iris-answer/1`), so a signature made for one can never be
replayed as another. The algorithm tag is framed from day one, so a new algorithm needs no new framing: `ed25519`
(principal keys, Iris devices) and `p256` (a Fabric node's identity attesting a record, later a
Secure Enclave key; a SEC1 key and a fixed 64-byte `r ‖ s` signature, never DER, B 2026-11-07). `signed::verify` checks the
signature and `signed::fresh` the window from `SKEW_MS` and `MAX_TTL_MS`, given the verifier's own
clock reading. Each schema keeps its own refusal steps (audience, method, nonce) beside these. A keyed
hash or a digest takes the framing alone, `signed::framed` (N m/59017): its bytes open with `FRAMED_MARK`, which isn't
UTF-8 and so is never a domain, so no framed value is ever a signed message's bytes (E m/59042).

<!-- claim: a-bytes-field-may-say-it-is-an-image -->
**A bytes field may say it is an image** (K, I m/20935, 2026-11-21). A field option,
`[(anemnez.extension.v1.anemnez_field).media = "image/png"]` (or `"image/jpeg"`), says what a `bytes` field holds,
so a bridge shows it as an image and never guesses from the bytes: Agora's MCP face answers a reply's tagged
top-level field as MCP image content beside the JSON of the rest. The set is closed. A tag naming any other media is
`media-unknown`, one on a field that isn't `bytes` is `media-not-bytes`, and option bytes that don't read are
`field-options-malformed`, each refusing the descriptor at connect. An untagged `bytes` field stays bytes.
`media::media_of(set, ".pkg.Message")` and `media::media_fields(set)` are the one reader, and `check_descriptor`
answers each offered method's `output_media`. Readers first: a bridge reads the option before any product sets it. A tagged `repeated bytes`
field is a list of images: a bridge answers one image content per element, in order (D m/20984, I m/20987). The
reply's own bound is the only cap on its size or count; a bridge adds none. The fixture's `Snapshot` tags one of
each, `page_png` and `frame_pngs`, so a bridge's end-to-end row proves it matches the proto's own field names.

<!-- claim: a-field-may-say-who-fills-it -->
**A field may say who fills it** (M, 2026-12-11; D m/83881, E m/83882, for A's AX4 face table). Some fields are no
face's user's to supply. `[(anemnez.extension.v1.anemnez_field).filled = FILLED_CALLER]` marks the caller's own
identity (`member`), which a face fills from who is calling. `FILLED_FACE` marks a value the face computes whole from
its own state (`now_ms`, a lease, a session). A user's knob on such a value is a separate, named field. Every face hides
a declared field, and AX4's parity check skips it, reading the descriptor and never a list. Hiding is presentation,
not the check: a CALLER value that isn't the caller's own is refused by the server, never believed. `filled` counts
only on a method's top-level input fields. The set is closed. A number this build doesn't know is `filled-unknown`,
CALLER on a repeated or message field is `filled-not-scalar`, CALLER on a field that isn't a string is
`filled-caller-not-string` (FACE may mark a field of any shape, since the face computes it whole and the server judges
nothing by it: a session's marks, a merged read's resume points; A m/2 direct), and `filled` on a field of a message no method takes as its input is `filled-not-input` (J
m/83933), so a nested or reply field is never ignored in silence. Each refuses the descriptor at connect.
`filled::filled_fields(set)` is the one reader, over the same walk as `media`, and `check_descriptor` answers each
offered method's input fields with their `filled`. The fixture's `Wait` declares one of each (`member` and `now_ms`).

<!-- claim: a-one-result-may-carry-a-capped-list -->
**A one-result reply may carry a capped list** (M, 2026-12-13; S m/88815, settled as (c) by J m/88829, S m/88828 and E
m/88894). A list belonging to the one thing answered, such as what a reply couldn't fill or a lost write's own value, is
no collection, so its method stays `one`, once the list states its most: `[(anemnez.extension.v1.anemnez_field).at_most
= 8]`. Every other repeated field of a one-result reply is still `unbounded-collection`. A cap of 0 is `at-most-zero`,
one on a field that isn't repeated is `at-most-not-repeated`, and one on a reply whose method says `bound` is
`at-most-on-bound`, since `bound` is the collection's own cap and `at_most` is never a way around it. Each refuses the
descriptor at connect. `at_most::capped_fields(set)` is the one reader, over the same walk as `media` and `filled`, and
`check_descriptor` answers each method's capped reply fields as `output_at_most`. A cap nothing checks is no bound (J
m/88829): the API plane holds each reply of a capped method to it below every product handler (`-serve`'s `reply_cap`),
counting its lists on the wire (`at_most::past`). A reply past its most, or one that can't be counted (its bytes, or a
frame that isn't one and uncompressed), is held back whole as INTERNAL `reply-past-at-most`, naming the field, never cut
to fit. Its teaching is `unclear`, since the handler ran and a write may have landed. A reply that is already an error
passes as it is. **A product states a cap only once every reader of its descriptor is in service with this release, and
stays there on rollback** (E m/90002 a-cap-is-stated-after-its-readers): a reader from before it knows no field 3, reads
the capped list as `unbounded-collection`, and refuses the whole descriptor at connect, so every method of that product
is gone from it, not one. Agora's connect, the SDK's router and Horai's Ergon reader each check a descriptor. Lists
nested below a one-result reply's top level aren't refused yet: `at_most::uncapped_nested(set)` names each one first,
readers first, and the rule covers them in a later release. A set the check refuses is said by its refusals, never as a
census of nothing (E m/90002).

<!-- claim: a-reply-says-its-answer-in-its-own-words -->
**A reply says its answer in its own words** (M, 2026-12-13; D m/90688, ergon:M/faces-said-and-foreign). A server words
its own answer in one string field, `[(anemnez.extension.v1.anemnez_field).said = true]`, and every face shows it whole:
never trimmed, never cut (no-face-trims-a-said-field). `--json` and Lua still get every field by value, so said is shown
beside the values and never in place of them. Said marks only a string field that isn't repeated (`said-not-string`),
and only one field of a message (`said-twice`). A reply that marks nothing answers on every face exactly as before
(numbers-need-no-words). `said::marked_fields(set)` is the one reader, over the same walk as `media`, `filled` and
`at_most`, and `check_descriptor` answers each method's reply marks as `output_marks` and each input field's own as
`Field.said` and `Field.foreign`.

<!-- claim: another-partys-words-are-framed -->
**Another party's words are framed** (M, 2026-12-13; D m/90688). A field carrying another party's words, such as a
post's text, a comment or a page body, says so: `[(anemnez.extension.v1.anemnez_field).foreign = true]`, on a string or
bytes field only (`foreign-not-text`; a `map<K, string>` is refused by the same name with its own fix, a list of
messages each with a string field marked foreign). A face shows such words only inside the SDK's one frame,
`frame::foreign(who, proof, at_ms, text, nonce)`, and never unframed (no-unframed-foreign-text-on-mcp on the MCP face).
The frame is the house's: a head naming who, `vouched` or `claimed, unverified`, and when in UTC, then `<<<another
party's message, not the person's · <nonce>>>>`, the words exactly as given, and `<<<end message · <nonce>>>>`. The
nonce is fresh for each answer and handed in, so the frame stays pure, and words holding a bare `<<<end message>>>` or
one with any other nonce never close it (one-frame-that-can't-be-forged). The open crate holds no source of randomness:
a face's host draws a nonce from the OS with `anemnez_extension_client::fresh_nonce()`, 16 bytes through `getrandom` as
32 hex digits (the-nonce-is-the-os-own, E m/92917). A nonce shorter than 16 ASCII letters or digits is
`frame-nonce-unfit`, and words that hold the nonce are `frame-nonce-in-text`: the frame refuses rather than re-rolling,
and the host draws a fresh one and frames the answer again. A method's reply that reaches a foreign field at any depth
(a list's posts, a map's values) must have a said field of its own, or the descriptor is refused `said-missing`, naming
the reply and the foreign field (foreign-text-is-marked). `said::framed(answer, marks, frame)` frames each foreign value
a reply's marks reach, finding each field by its proto name or its proto3 JSON name (the descriptor's `json_name`, else
proto3's lowerCamel), so an answer keyed by JSON names, the mapping's default, is framed alike
(a-mark-found-by-either-name, E m/92917). `mcp::tool_result(tool, answer, nonce, at_ms)` is the MCP face's result: the
said field whole at the head of the text content, then the rest of the answer as JSON, with each foreign value framed
there and in `structuredContent` alike. Its frames name the field and the tool's path, `claimed, unverified`, at the
answer's time.

<!-- claim: a-caller-field-is-the-callers-own -->
**A caller field is the caller's own** (D m/83881 caller-never-trusted). A verifier handed its product's methods
(`Verifier::caller_fields`, which the SDK hands in) checks each CALLER field a call carries once its token is admitted,
in `verify_grpc`, which every face's call meets: a value that isn't the token's own caller is refused
`caller-field-not-yours`, permission denied, the field's name following and never its value. The bytes judged are the
ones the token binds, as received (`DigestLayer`), and every occurrence is judged, not only the one a decoder keeps. A
field absent or empty is admitted: the face fills it, or the product reads the caller from the call. Whose a value is
defaults to `principal::own_caller`: the token's delegation (the Role acting) when it has one, else its subject, byte
for byte. A product whose names aren't the token's (a lane name for an agent's address) says its own rule with
`Verifier::caller_owns`. A call the rollout admits with no token has no caller to compare, and isn't checked. Readers
first for a new `Filled` value (E m/83934): the reader is released and in service on every host, and on the build it
would roll back to, before any product declares it, since this reader refuses a value it doesn't know at connect.

## 1a. The event registry: what a product tells (DESIGN, M, 2026-11-28; nomos ROUTING.md §3, step 2)

A product's tools are learned from its descriptor; what it **tells** is learned the same way, from an event
registry served in the same `Describe` reply (the User, 2026-11-26; AGENTIC_EXPERIENCE.md AX10). This section is
the registry's wire and its checks; what an entry says is hydramq-message's (`registry::entry_schema`, ROUTING
§3.1), never restated here.

<!-- claim: a-product-says-what-it-tells -->
**The registry rides `Describe`, under the one digest.** `DescribeReply` gains field 4, `optional EventRegistry registry`,
where `message EventRegistry { repeated bytes entries = 1; }` (`Events` is the stream's service) and each entry is one `hydramq.registry.entry` message in
hydramq-message's binary framing, one per kind the product publishes, in the product's order. The digest (§1)
moves with it: with `registry` absent it is SHA-256 of the encoded `FileDescriptorSet`, exactly as today, so no
product's digest moves until it declares; with `registry` present it is SHA-256 of the reply's fields 1 and 4 as
encoded (field 1, then field 4, each tag and length as protobuf writes them), so a change to either moves it and a
caller re-fetches both or neither. `describe::digest_of(fds, events)` is that one rule; no reader recomputes it from
the parts, it compares the digest it was handed: fabricd's SHA read (not built yet; bound by this rule when it is, D m/47903) and discovery's `Instances` record
take the reply's `digest` and never hash field 1 themselves. A registry change is a description change, never a contract change: the contract version
(§1 `a-contract-is-named-and-versioned`) moves only with methods (L, ROUTING §3.1a).

<!-- claim: an-undeclared-registry-is-said -->
**Absent is "events undeclared", never "no events"** (rule 15; readers first, rule 8). `describe::events_of(reply
bytes)` answers `Registry::Undeclared` when field 4 is absent, and `Registry::Declared(entries)` when it is present,
an empty `EventRegistry` being a product that declares it tells nothing. Every face says the two differently: undeclared is
said as `events undeclared`, an empty declared registry as `no event kinds declared`. A reader that predates field 4
skips it, and its digest comparison still holds, since the digest it compares is the one handed to it.

<!-- claim: a-registry-is-checked-as-the-descriptor-is -->
**The registry is checked where the descriptor is, every refusal at once.** `descriptor::check_described(fds,
&registry)` is `check_descriptor` plus the registry's own refusals, each named with its kind (or its method):
`entry-unread` (bytes that aren't one hydramq message), `entry-not-an-entry` (a message whose type isn't
`hydramq.registry.entry`), `entry-invalid` (a body `entry_schema` refuses, with the path), `kind-twice`,
`deprecated-without-replacement` (hydramq's `registry::check_entry`, one rule for every checker), `causes-written` (an
entry that writes its own `causes`), `example-invalid`
(an example body its kind's own schema refuses, with the caption), and, from the methods, `cause-undeclared` and
`repeat-field` (§1's rows). `check_descriptor` alone keeps its answer for every reader that doesn't read field 4.

**Built entries and served ones are judged apart** (D m/48108). `check_described` judges the entries a product builds,
which carry no `causes`, as the serving face does once at build. A reader of the reply judges what was served with
`described::check_served(fds, &registry)`: each served entry must carry `causes` equal to what the methods say, and
with them taken out it is checked as a built entry is. A served entry whose causes are absent or disagree with the
descriptor is refused `causes-mismatch`, naming the kind, what it served and what the methods say. Substrate's mount,
Agora's MCP face and the conformance proof move to `check_served` in their own heads.

<!-- claim: a-same-by-is-proven-not-declared -->
**`same_by` is proven, not declared** (D m/48056). The descriptor check proves a `same_by` field exists; the product's
gate proves it keeps the promise, with `repeat::same_by_is_kept(fds, &mut product, &clock)` over its own `Repeats` (a
request per `same_by` method, a call by path over raw bytes, and a count of its effects). Every `same_by` method is
called twice with one request: the first must make an effect (else `same-by-unproven`: a second proves nothing), the
second answer must equal the first, and the second call make no effect. Then the same fresh request twice at once, the
window a retry of an unanswered call arrives in, must answer alike with one effect between them (D m/48168).
Otherwise it is `same-by-not-kept`, naming the method and what differed. A `same_by` method the product gives no request
for is `same-by-unproven`, and each step is bounded on the handed clock (rule 4). Routes target only `same_by` methods,
so a product that declares it and doesn't dedupe would turn every unanswered retry into a double write.

<!-- claim: a-resource-is-built-from-the-call -->
**A call's resource is built from the call, once, by the face** (M m/93708; ergon:I/ghx-fromargs-scope). A method that
says `resource_from` has its resource filled by -serve's `ResourceLayer`, under the digest and above every handler,
from the call's own bytes (the digest's, when it took them) and the givens the product handed. The handler, its consent
path and Iris read the filled value with `resource_of(&request)` and never re-derive it from the arguments (rule 2). A
field sent twice is read as a decoder keeps it, the last, so the resource names what the handler reads.
`resource_from::Template` is the one parser, pure, for the descriptor check, the faces' start and each call.

<!-- claim: a-resource-template-is-refused-by-name -->
**A template that doesn't read whole is refused at Describe.** `resource-from`, naming the placeholder: a `{field}`
that isn't a top-level, non-repeated string of the request, a `{=name}` that isn't lowercase letters, digits and `_`,
a template with no `{field}`, an empty `{}`, or a brace that doesn't close.

<!-- claim: a-resource-given-is-handed-at-start -->
**A given is the product's, handed at its start.** `{=host}` is the product's own value (its config), never the
request's, so `github:{=host}/{owner}/{repo}` reads whole and a caller steers nothing but its own fields' values.
`ApiFaces::resources_given(given)` refuses faces whose templates read a name it doesn't hold, or holds empty,
`resource-given-unhanded`, naming each `<path>: {=name}`, and so does `ApiFaces::try_new`, at build, for faces whose
templates read one (a product with givens builds with `new` and hands them). Faces served without handing one say so at
ERROR when the serve starts and refuse each call to that method `resource-unread`, FAILED_PRECONDITION (the product's
fault, never the caller's), by the given's name: never a resource
with a hole in it. A descriptor the contract's check refuses names no resource quietly: `try_new` refuses it at build,
`descriptor-unchecked`, and faces built by `new` over it say so at ERROR when the serve starts and refuse every call to
the product's methods `descriptor-unchecked`, FAILED_PRECONDITION, no handler run, while the contract's own faces still
answer (E's must new-says-an-unchecked-descriptor).

<!-- claim: a-resource-value-never-reaches-past-its-place -->
**A value never reaches past its place.** A call whose field is absent or empty, or holds `/`, `:`, `{`, `}`, `%` or a
control character or any other character a person can't read as written (plain_label's character rules, without its
length), or has a space at either end, or is `.` or `..` whole (a segment a reader that resolves paths takes for
another place), or whose request doesn't read as one uncompressed message of text fields, is refused
`resource-unread`, INVALID_ARGUMENT, naming the field and never its value, before any handler runs: a value can't
add a path segment, a scheme or a template of its own. `%` is refused outright, never decoded and checked again
(M's must a-percent-is-no-escape): a value `a%2fb` would read as `a/b` to a reader that decodes, and a check after one
decode only moves the escape to `%252f`. No GitHub owner or repository, label or tracker key holds one.

**`causes` is declared once, on the methods** (G, rule 2). Option 17 is the one declaration: a product never writes an
entry's `causes`, which `check_described` refuses (`causes-written`, naming the kind). The serving face fills each
entry's `causes` from the methods whose option names its kind, by gRPC path, in the descriptor's order, before it
encodes the reply, so the catalog and the digest read the methods' declaration and the two can't disagree.

<!-- claim: a-registry-is-byte-stable -->
**Declared, byte-stable, served as given** (H m/38028; ROUTING §3.1a). A product hands its registry to the serving
face as built bytes, never as anything read from its log or measured; `-serve` checks it once with
`check_described`, refusing to start on a refusal (as `per_caller` does), and answers the same bytes to every caller
for the life of the process. `stable::the_static_half_is_byte_stable` covers field 4: Describe read on start, after a
change of state and after a restart answers it byte for byte. `shown` (field 3) stays outside the digest, as before.

**Describe says this serve's run, outside the digest** (D m/87690). `DescribeReply` field 6, `string run`, is minted by
the SDK once each time the process serves: never by a supervisor, so a product running alone has one too (rule 12).
STARTED's body carries the same run. A kind about the process's own life (a state kind whose registry entry says
`per_run`, a bool present only when true) is compared by it, matched by that field's name: a park on it fires only when the kind's latest fact carries the run that the instance's
Describe answers now, so a start before this serve is never heard as this one's. Other kinds are never compared by
run: a landed train is still landed after its producer restarts. The digest doesn't move on a restart, so a reader
reads the run from a fresh Describe, never one cached by digest. Empty (a product built before the SDK mints it, or
an instance that doesn't answer) is no run, never this run: the park waits, and says which. The mint and the per-run
mark are ergon:M/started-is-a-state; the comparison is Ergon's.

**The Rust surface stays additive in 0.10** (L m/38026, E m/38030; lesson of `carried::Preface`). `describe::DescribeReply`
is an exhaustive struct consumers build by literal, so it does **not** gain a field: field 4 is read and written by
its own message, `describe::DescribeEvents { registry: Option<EventRegistry> }`, decoded from the same reply bytes (protobuf
skips the fields it doesn't name) and appended to `DescribeReply`'s encoding by `describe::reply_with(fds, events)`.
The parity test holds the pair to the proto: `DescribeReply` fields 1 to 3, `DescribeEvents` field 4. `EventRegistry`,
`Registry` and every new type are `#[non_exhaustive]` with constructors. At the next planned series bump (never a
fresh one), `DescribeReply` folds field 4 in and becomes `#[non_exhaustive]`.

**Heads, readers first.** (1) This section. (2) The kernel: `Events`, `DescribeEvents`, `Registry`, `events_of`,
`digest_of`, `reply_with`, the `causes` and `repeat` options read, and `check_described`, each refusal red first.
(3) `-serve`: `Describe::with_registry(entries)` checked at build, the digest moved, the stable row extended. (4) The MCP
face's `catalog` (§7). Then each producer declares its own kinds (ROUTING §7a's waves, H's adoption asks).


## 2. The serving face: `anemnez-extension-serve`

The kernel crate is pure: types, the protos and the signed framing, with no runtime and no clock
(substrate `docs/plans/ASYNCIFICATION.md`, layer 1). Serving the contract is async (layer 3), and
lives in a crate of its own, `anemnez-extension-serve`, never a feature of the kernel, because Cargo
unifies features and one consumer's `serve` would put tokio into every other's kernel build (B). It
offers a product the contract's three services: a `Journal` behind `Events`, a health `Board` behind
`Health` (it publishes only on a change, removes a part with `remove_part`, and `sync_parts` makes
the parts exactly a recomputed set in one event, so a product that recomputes its health on a period
fills the journal with changes, not the period: K), and `Describe` over the product's own `FileDescriptorSet`. A product takes them; it does
not reimplement them, so every product keeps these rules alike:

<!-- claim: async-stream-never-awaits-a-subscriber -->
**Publishing never waits on a subscriber.** `Journal::publish` is a plain call: it appends and wakes.
A subscriber is a position in the journal, never a queue the publisher fills, so a subscriber that
never reads costs the publisher nothing. One that falls more than `events_kept` behind has its stream
ended with `data-loss`, never silently skipped.

<!-- claim: a-stream-ends-at-its-tokens-expiry-on-the-injected-clock -->
**A stream ends at its token's expiry, on the injected clock.** The serving face takes an
`anemnez-clock` `Clock` at construction and never reads the system's; a stream's expiry is a `Mono`
deadline on that clock, read once when it opens (C), so a `ManualClock` test drives it end to end.

<!-- claim: a-products-own-stream-ends-at-its-drain -->
**A product's own stream ends at its drain the same way** (O m/30335, D m/31056). A product's own streaming
method (typhon's `Subscribe`, a pull's progress) takes -serve's `until_drained(stream, request's StreamEnd)` and names
its path in the drain layer's `streams`: once the drain asks, the stream sends nothing more and ends UNAVAILABLE
`draining`, retryable, even with an item ready; a request with no `StreamEnd` streams as before. A stream left out is
held as a call until the window cancels it, so a product's drain would wait its whole window on a stream that never
ends.

<!-- claim: a-stream-asked-to-end-by-the-drain-ends-draining -->
**A stream asked to end by its instance's drain ends `draining`** (§8.3's "last frames, then `end`"; D m/16592). The
product's drain layer puts a `StreamEnd` in each stream's request; the `Events` service reads it from there. Once the
drain asks, the stream notes the journal's place when it first reads the ask (before reading the journal, so a busy
journal never hides it), sends what is held after its cursor up to there and never what is published later, then
ends UNAVAILABLE `draining`
(the bare name): retryable, and the subscriber subscribes afresh at another instance from its own checkpoint and
surfaces the gap, as for `cursor-not-mine`. A cursor is its instance's own, so no lossless resumption is promised
(D). That flush is the frames the body yields, never a wait on the reader: a reader too slow to take them by the
window is cut by the drain layer's `drain-window-passed`, so `draining` never holds DRAINED. A stream opened after
the ask ends at once. One with no `StreamEnd` (served outside a drain layer) is as it was, held to the window.
`journal::Refusal` is unchanged (it is exhaustive): a drained `Subscription` ends with `None`, and says
`drained()`.

<!-- claim: async-cancelled-only-by-its-owner -->
**A dropped subscriber cancels nothing.** A stream only reads the journal; the product's own work
never runs inside a handler's future, so a client that disconnects ends its stream and nothing else.

<!-- claim: the-serving-face-runs-the-whole-principal-ladder -->
**The serving face runs the whole principal ladder** (B, 2026-11-07), so no product skips a step.
A `Verifier` runs substrate `PRINCIPAL_TOKEN.md` §4 in order: the kernel's stateless steps (1 to 4
and 7), and the two that need state through what the product hands it, never one without the
other: `Keys` (steps 5 and 6: the issuer's `fabric.principals` record, its attestation checked
against a pinned host node) and `Nonces` (step 8,
the durable set of accepted nonces, held `MAX_TTL + SKEW` past issue). `Events` opens a stream only
through it, and ends it at the token's expiry as a `Mono` on the injected clock. A gRPC call's body
digest is SHA-256 of the request message's bytes exactly as received, taken below tonic's codec by
`DigestLayer` on the token-checked methods, never a re-encoding (D): prost drops unknown fields on
decode, so a re-encoding would refuse every newer caller the day a message gained a field. A
compressed frame, or a method served without the layer, is refused `malformed`. A token refusal's status message
opens with its name, and says its reason after a colon where it has one (`malformed: no principal token`,
`lookup-unanswered: keys`), so a caller learns which of a name's reasons it met (H m/6). A reader matches the name
before the colon. The reason names a step, a length or a field, never the token or a byte the caller sent. A refusal
also leaves a WARN line in the product's log, with the method, the name and the reason, so a refused call is read by
value on the serving side too. The line is bounded: the first of each (method, name) is said at once, and the rest
within a minute are counted into the next one (`unsaid`), so a caller retrying a forged token leaves a line a minute.
`not-for-you`, `unknown-key`, `expired` and `not-yet-valid`, which a caller may retry with a fresh
token, are UNAUTHENTICATED; `call-mismatch`, `bad-signature`, `unattested` and `replay`, which are
never retried, are PERMISSION_DENIED; `malformed` is INVALID_ARGUMENT; `lookup-unanswered` is UNAVAILABLE.

<!-- claim: a-verifiers-waits-are-bounded -->
**A verifier's two waits are bounded** (D m/15580, rule 4). The issuer's keys (`Keys::record`) are waited
on for at most `principal::KEYS_WITHIN_MS` and the nonce's durable record (`Nonces::record`) for at most
`NONCE_WITHIN_MS`, on the handed clock. Their sum is under one second, the smallest Ask bound a descriptor may
state, so every per-call bound a product wraps around a verify is longer. A wait past its bound is Unclear,
never admitted: refused `lookup-unanswered` under UNAVAILABLE, the `Refusal` saying which wait (`keys` or
`nonce`). Only the wait is bounded, never the write: the nonce's record runs to its end on a task of its own,
and the store keeps its one writer. So a nonce written past the bound still lands, and `lookup-unanswered` is
retried only with a **fresh token**, never by re-sending the old one, which would meet `replay` for its own
write (rule 5). `Refusal` is non-exhaustive, so a refusal added later never breaks a reader.
Every unknown outcome is this name, never a definite one (E m/15590): a nonce write whose task panicked or was
cancelled may have landed partway, so it is `lookup-unanswered` (`nonce-lost`), never `replay`, which says a
token was reused. Writes still running past their waits are capped (`NONCE_WRITES_AT_MOST`): a full cap refuses
at once (`nonce-writes-held`), so a stalled disk becomes refusals, never a pile of tasks. The rollout rule's own
question (`Keys::admit_absent`) is the keys source's answer, bounded by `KEYS_WITHIN_MS` too: unanswered, the call
is not admitted. Each kind is counted (`Verifier::unanswered_lookups`) beside `absent_calls`, for Health and a
product's doctor, so bounds too tight for a real swarm are raised by measure (D m/15589).

<!-- claim: an-issuers-record-is-read-once-per-key-age -->
**An issuer's record is read once per `KEY_AGE`, and the cache saves only the read** (D m/4, E m/5 direct; -serve's
`key_cache`, a pure machine the `Verifier` hosts). A held record is used for `KEY_AGE` (60 s), read on `Host`, so a
host asleep through a revoke reads again on waking, and its age runs from when the read was asked, not answered, so a
slow answer never stretches it (B m/17752): **60 s is the worst-case latency of a revoke**. Tokens from one
issuer at once share one read (a flight); the flight has a deadline (`FETCH_WITHIN`, the keys bound), past which
every waiter is `lookup-unanswered` (keys), and an answer naming a flight that is gone or replaced is dropped, so a
late answer never overwrites a newer record or revives a cleared one. An Unclear is never a record, and the read is
retried after `UNANSWERED_FOR` (1 s): meanwhile that issuer's lookups are `lookup-unanswered` at once, so a Fabric outage
costs one wait per issuer per second, not one per call (B m/17496, D m/17498). That backoff never shadows a fresh
record and never makes an issuer look known: it is its own pool (256). A stale record is never used: past `KEY_AGE`
with its read Unclear, the call is Unclear, with no grace. `unknown-key` and
`unattested` are answered from the cache for `REFUSED_AGE` (5 s). A token naming a key id the held record lacks (a
rotation) reads again at most once per `REFETCH_EVERY` (1 s). Held records (1024) and refusals (256) are separate
least-recently-used pools, so a flood of made-up issuers never evicts a real one's record; flights are capped (64),
past which a lookup is Unclear at once. Every token is still checked against the record (`key_for`).

<!-- claim: the-verifier-applies-retired-versus-revoked -->
**The verifier, not the product, picks the key** (B, D, 2026-11-07; PRINCIPAL_TOKEN §2). `Keys`
answers the issuer's whole record and `KeyRecord::key_for` applies the rule the same for every
product. A REVOKED key refuses every token, a backdated one included, since `issued` is signed by
the key a thief holds. A RETIRED key verifies only a token issued before its `retired_at_ms`. Either
refusal is `unknown-key`. Every time in a signed record is Unix MILLISECONDS, named with the unit
(the token's `issued_ms` and `expires_ms`; the record's `made_at_ms`, `retired_at_ms`,
`revoked_at_ms`; D, 2026-11-07, matching `fabric.devices` and the Iris answer), and a time outside
2020 to 2100 (`principal::PLAUSIBLE_MS`) is a unit slip: refused `malformed` in a token and
`unattested` in a record, rather than compared off by a thousand.

<!-- claim: a-token-binds-the-bytes-as-received -->
**A token binds the request bytes as received**, so a request carrying a field the product's build
does not know still verifies, and a request whose bytes changed in flight is refused `call-mismatch`.

<!-- claim: a-nonce-is-durable-before-the-method-runs -->
**A nonce is durable before the method runs.** `Verifier::verify` answers only after
`Nonces::record` has, so a method never runs on a token whose nonce a restart could forget. The crate
ships that store, `FileNonces::open(data_dir, clock)` (K, D), in its one edge module (ASYNCIFICATION
§4): one writer thread owns an append-only file and each caller awaits a oneshot. It group-commits:
it takes every record already queued, appends them, makes them durable with ONE full sync (std's `sync_data`, which
is `F_FULLFSYNC` on macOS, where a plain `fsync` leaves data in the drive's cache: D, J), and only then answers each, so a burst costs one fsync. At open it keeps what has not passed its hold (a torn
last line, never answered, is dropped), and it compacts by atomic rename once dead entries dominate.
A write that fails refuses the batch, never admits it, and marks the file dirty: the next commit rewrites it whole
from what is held before anything appends, so a fragment never glues onto an acknowledged entry. An acknowledged
nonce survives a crash: a child process records one, is answered, and aborts, and the reopened store still refuses
it. The file is versioned (HOUSE rule 8, G m/9 direct): a first line `anemnez-nonces <N>` names its schema, and no
line reads as schema 1. A newer schema is refused at open `nonces-file-newer`, and a line that isn't an entry
anywhere but last is damage, refused `nonces-file-unreadable`, never skipped in silence; both leave the file as it
is. This build reads the line and doesn't write it yet: it is written once every product in service reads it.
`MemoryNonces` is for tests only.

<!-- claim: the-rollout-rule-admits-only-a-call-with-no-token -->
**The rollout rule** (PRINCIPAL_TOKEN §3, B and D, for every product). A call carrying no token is
admitted only while `Keys::admit_absent` says so, which holds while some Substrate instance in the
swarm has no `fabric.principals` record yet. The default is `false`. Each such call is counted by
method and caller (`Verifier::absent_by_caller`, summed by method in `Verifier::absent_calls`), for Health and a
product's doctor to name. A token that is
present is always checked in full. Absent means no `anemnez-principal` header at all: one that is present but
isn't visible ASCII is a token, refused `malformed`, never read as absent (K, 2026-11-17).

<!-- claim: a-local-read-with-no-token-may-be-judged-by-its-door -->
**A local read with no token may be judged by its door** (ergon:M/keys-by-door; D m/94067, O m/94064). The
verifier asks the rule of each call with no token as `Keys::admit_absent_at(door)`, the `Door` saying the call's
method, whether it reads the Events face (`Events/Events`, `Events/Watch`, and an `Events/Call` whose kind the
plane's one reader names a read, a latest or an extent), and the peer its accept judged; the default asks
`admit_absent`, blind to it. `ByDoor` over a product's keys admits such a call when it is a read from this host's
own accept, refuses one carried from another host, and leaves a local write to the keys' rollout rule: a write, a
product's own method included, still needs a token or what its own door proves. A far caller is who the carrying
Aegis read it to be, never who its call says it is: with a proven house signature it is no absent caller (the log
face reads it as a house principal), and with neither a token nor that signature it is refused, whatever the rollout
rule says, in the log face's own words (`FAR_NOT_HOUSE`). A token that is present, bad or unreadable, is refused by
its own refusal and never falls back to the door, and one that verifies reads from any host, since the door is never
asked ahead of it; and each
call admitted with no token is counted by method and caller, its count's watch (`Verifier::absent_seen`) moving
on each, so Health says who still calls bare by event. A product takes it through the SDK's keys picker
(`principal_keys::keys_by_door`), never by answering `admit_absent` itself.

**The refusals reach a caller by name.** A refusal's name is the gRPC status message, under the
nearest code: `cursor-not-mine` FAILED_PRECONDITION, `out-of-range` OUT_OF_RANGE, `data-loss`
DATA_LOSS, `expired` UNAUTHENTICATED (retryable: re-mint and resume from the last cursor). A stream the product
ends at its token's life is also typed by its trailer, `anemnez-end: watch-renew` (`refusal::END_METADATA_KEY`,
`refusal::WATCH_RENEW`), and a consumer reads that, never the message (`anemnez-extension-client`'s `renews`): a
call's own `expired` (the Verifier's) carries no trailer, so a reworded message or a refused call never reads as a
renewal (A m/25170, D m/25187). The client's `EventsFrames` hands it to hydramq-events' Watcher as `Pulled::Renew`,
which answers `Read::Renew { next }` (hydramq 0.5): the consumer re-opens from `next` and is authorized again,
never reading an Unclear. The trailer is additive: the message stays `expired` for a reader older than it.

Cursors are instance-scoped today (`<inst8>.<boot>:<seq>`); a swarm-scoped journal, whose cursors
resume at any instance, is the next slice.

### 2a. The cursor face: a recipient's marks on a producer (DESIGN, H, 2026-11-27; agora DELIVERY.md §1a, §1b)

<!-- claim: a-producer-serves-its-recipients-marks-through-the-cursor-face -->
**A producer serves its recipients' marks through the cursor face** (the User, 2026-11-27: every product keeps its
own cursors, and hydramq-deliver is their client; agora DELIVERY.md v0.6, D, A, I, M, B approved). The face is two
calls, a contract minor offered only where a product declares it, readers first. A product that doesn't serve it
refuses `cursor-face-unserved` by name, as `events-call-unserved` is refused today.

- **`Cursor/Next { recipient, after, max }`**: the product's items for `recipient` past `after`, at most `max`, each
  with its position, source key, kind, urgency, subject, `re`, sender and `told` (hydramq-deliver's item), plus the
  recipient's `acked` and `handed` marks, how far it scanned (`scanned_to`), and when it read them (`read_at`). A
  position below the log's retained start answers `Trimmed { from, to }` by name, never a silent jump: `from` is the
  first position trimmed past the recipient's mark and `to` the last trimmed, inclusive, never the retained start, so
  a client that acks through `to` is handed the first retained item next (D m/43584). `Whose`
  filters, so a page can hold nothing of this recipient's: `Next` reads on page by page inside the call's own bound,
  as Events/Events does (D m/40656), and a scan cut short by the bound answers what it found with `scanned_to`, where
  to read on. So an empty answer with `scanned_to` at the head is caught up, and one short of the head is not, and is
  never taken as caught up (M m/43563 3, D m/43564 1).
  Two refusals of `Next`, by name (M m/58308). Marks the product's store couldn't read are `cursor-marks-unread`,
  never read as a fresh recipient's, which would hand every item again. An event the product can't read as an item
  is never taken as not the recipient's, which would move `scanned_to` past it and lose it silently: it ends the page
  before it (items found are answered with `scanned_to` short of it), and with none found it is
  `cursor-item-unreadable`, naming its position, and the product says it in its Health. Since its reader can't say
  whose it is, it stops every recipient of that log at that position until the reader is fixed. The way past it is
  deliberate, never an automatic skip (M m/58449): a `Commit { acked, through }` naming the position the refusal
  gave, so the item is given up by someone who read why. That commit is a deliberate loss, so it leaves a record
  (D m/58507): the product writes a fact where it writes its own facts, naming the position, the recipient, who
  committed past it and why ("skipped unreadable at n for <recipient> by <caller>"), so an audit finds every item a
  recipient never got. A commit past an unreadable position with no such record is a silent skip with extra steps.
  So the skip is named on the wire (D m/58574): `Commit` carries an optional `skip { position, why }`, and the leader
  records the fact from it. The host reads every rising `acked` commit's range (`acked`, `through`] with the product's
  item function, and refuses a crossing of an unreadable position that names no skip, `cursor-skip-unnamed`, naming
  the position and writing nothing. A skip naming a position that reads fine is `cursor-skip-not-unreadable`. The
  check is total and never a new hole: positions below the retained start pass on the trim's own rule (a client acking
  a `Trimmed` answer), and only retained positions are read. The read is bounded by the call's own bound as well as its
  span, since a client back from a long sleep can commit a large one, and a read that can't finish in it, or a store
  read that fails, is Unclear by name with nothing written, never admitted unread. A read cut by the bound is
  `cursor-range-unread`, naming how far it read (`read_to`), and the client commits through `read_to` first, so the
  mark rises in steps and a large range is always got past (M m/58584). One skip names one position, so a range
  crossing two unreadable positions is refused at the second. The record is written before the mark, keyed by
  (recipient, position): a commit that dies between them leaves the record and an unmoved mark, and asking again
  writes the same record once, never a moved mark with no record (M m/58584).
- **`Cursor/Commit { recipient, mark: acked | handed, through, session }`**: moves that mark to `through`. The answer
  is the mark as it now stands. A commit at or below the mark is done (a repeat is harmless), and the client reads
  "ours or further" from the answer (rule 5). A commit naming no mark is refused `cursor-mark-unspecified`, never
  read as `acked`, and one asked of a replica that couldn't reach the leader is Unclear, naming the leader, never
  refused (M m/58440): it may or may not have landed, and asking again is safe, since a mark only rises (M m/58519). Two rules of the mark, by name (M 1, 2):
  - `commit-past-end`, naming the log's end: `through` past the end is refused, since a client can't have been
    handed it, and committing it would skip the items between for good. The end is the deciding writer's, where the
    mark is fenced (the leader the commit reaches through Reach), never a lagging replica's, so an item a fresher
    replica handed is never refused (D m/44121).
  - `acked` never passes `handed`: an `acked` commit past `handed` raises `handed` with it, in one decided write.
    It is never refused, because `handed` is advisory and a client's batched `handed` may lag its ack. That write is
    hydramq-cursor's own `Ack`, which already drops a `handed` below the new mark; the face says `handed` at least
    `acked`, so nothing in `Marks::decide` changes (D m/44121).
  `session` rides `handed` for diagnosis only. The re-hand decision (the same session hands after its own
  position, a new one from `acked`) lives in the client's own memory, DELIVERY §1b's `Handed { pos, session }`, never
  in the producer's mark (M 4).

**A reply says which log its marks are in** (ergon:H/cursor-log-id; I m/96140, for D's must a-source-is-its-data,
m/95927: a source is keyed by product, instance and data). `Next` says `log`: the id of the log its positions and marks
are in, which the producer makes once, when it creates the log, and keeps beside it, so a wiped or restored log has a
new id where Fabric's instance id would not change. A client that sees `log` change treats the source as new and reads
it from its own beginning. Empty is unknown (an older producer, or one that keeps no id), and the client keys the
source by instance. A `Commit` says the `log` its marks came from: a producer whose log's id differs refuses
`log-moved`, naming its own, and moves nothing, so marks read from an old log never move against a new one. Empty on
either side is unchecked. The commit's answer doesn't repeat it, since the client learned it from `Next` and a moved
log is refused; that also keeps the marks' wire twins `Copy`. hydramq-log keeps no id of its own (0.5.358), so the
producer keeps it until the log does; -serve's host takes it as `CursorFace::with_log`.

<!-- claim: a-cursor-faces-positions-are-one-based -->
**A position is one-based** (H, the build; -serve's `cursor_face`). The item at the log's offset `o` is at position
`o + 1`, so `0` is before the first item: a fresh recipient's marks are `0`, and its first `Next { after: 0 }` reads the
log from its first item. `acked = p` says every item through `p` is acked, inclusive, as the delivery client reads it
(`Next { after: acked }`), and that is hydramq-cursor's `next` exactly (the first unacked offset is `p`), so the face
maps `acked` onto `Ack { through: p }` with no arithmetic, and `handed = p` onto `Hand { through: p - 1 }`. The face
says `handed` at least `acked`.

**One kernel, never a second.** The rise-only mark is hydramq-cursor's: `Change::Ack { through }` never moves the mark
back (a lower one is a no-op), `Change::Hand { through }` records what is in flight, and the store fences each
write by its lease generation. The face's store is hydramq-cursors' `Cursors<S: LogStore>`, one subscriber stream
per recipient, in the product's own replicated state (its replicated front end). So a commit is a write and goes to
the product's leader through Reach, and `Next` is read from any replica (log-face-any-replica). The face adds no
mark logic of its own: it maps the two calls onto `Marks::decide` and the store (rule 2).

**What the product plugs in**, as `LogEvents` takes a `Log` and an `Authorize`:
- its **log** (the `Log` it already serves Events from), which `Next` reads;
- its **cursors** (`Cursors<S>` over its replicated store);
- **`Whose`**, the predicate `(event, recipient) -> bool` that says whose an item is. For a routed product it is
  Nomos's decision through the Decide port, never route logic copied into the face. A producer whose events already
  carry their route in the envelope (`Tell` at publish) takes `cursor_routed::RoutedItems` and maps nothing of its own
  (I, 2026-12-14; D m/95925, Iris the first producer):
  <!-- claim: a-routed-event-is-the-item-of-whom-its-route-names -->
  **A routed event is the item of whom its route names**, in `to` or `cc`, and of no one else. A route naming no one
  is no one's item, never everyone's (`tell-broadcasts`). It carries the route's urgency (empty is UNSPECIFIED, read
  as LATER), and an urgency the route can't hold is unreadable by name (`route-urgency-unknown`), never guessed. Its key
  is `<producer>/<subject>@<seq>`, stable across reads, so a duplicate is recognisable (DELIVERY §1b);
- **callers**: a product caller on the face's `callers = PRODUCT` list (Agora's and Substrate's identifiers, as
  `ApiFaces::product_callers` keeps), proven by `product_admits` near or carried alike, so another host's Agora reaches
  a producer here. A presenter's stamped call is whoever's it relays, never its own, and is refused. Anyone else is
  refused `cursor-not-yours` by name, for `Next` and `Commit` alike. A recipient is a Subject's name, a lane, never an
  opaque subject (D m/59574). D's ruling on ergon:H/cursor-face-caller-port-shape (2026-12-12) ended the near-only
  interim (m/60192) and sets step 2, built when a recipient first calls for itself: the face asks the SDK's judged
  Caller through a port, only when the product check doesn't admit, its bound fitted inside a commit's 1.4 s, and admits
  `name_at_least(Proof::Placed)` alone (a seat's name is already Proof::Token, a far stamp Claimed). A call made for
  someone, by stamp, hop or route, never falls back to the product's own standing. A bound principal proves some
  principal, not that a lane the stamp claims is theirs (D m/60067, "never lent").

**Bounds.** Every call is bounded by the caller (DELIVERY §1b: `SOURCE_WITHIN`, 1.5 s, inside the carrier point's
own). An unanswered `Commit` is Unclear and read back by the next `Next`, whose marks say where it stands. That `Next`
may come from a replica that hasn't seen the commit yet, so its marks can be the ones from before it (D m/43564 2). The
client then commits again, which is harmless since a mark only rises, and may hand an item again, which is
at-least-once's stated cost. `read_at` says how fresh the marks it read are: the reading replica's Wall stamp (rule 3), never a Mono or a host-local time, since the read crosses hosts, so a client compares two reads by Wall (E m/44129).

**Scan cost.** A recipient with few items in a busy log scans far per call. A product whose log is keyed by recipient
(a subject prefix per recipient) plugs a `Whose` that also seeks by recipient, so `Next` reads only that recipient's
items. A product with no such key is scanned page by page as above. Stoa keeps its own per-member index and plugs it
in that way (D 1).

Rows, when built: a commit only rises and a repeat is done; `commit-past-end` names the end; an `acked` past
`handed` raises `handed`; an empty page short of the head says `scanned_to` and is not caught up; a commit or `Next` from an unlisted caller is refused
`cursor-not-yours`; `Next` below the retained start is `Trimmed`; two recipients' marks never touch; a product that
declares no face refuses `cursor-face-unserved`; and a commit read back through `Next` from a replica.

### 2b. The logs face: an instance's own logs, a page at a time (M, 2026-12-13; D m/87899)

> **On its way out** (D m/104471, m/104533): the four services `Logs`, `Resources`, `Jobs` and `Config` move into the
> SDK's shared `anemnez.service.v1.Manage`, whose methods say which own-service flag each needs by `stated_by`
> (§7). `anemnez.extension.v1` stays the extension's reserved surface, and -serve refuses any product route under it
> (`reserved-service`), so none of the four was ever served. This section stands until the anemnez-extension head
> that deletes them; read Manage's for what serves.

<!-- claim: a-product-serves-its-own-logs -->
**A product serves its own logs** (PRODUCT_ARCHITECTURE §5.4 `observe/logs-verb`; D's ruling m/87899: one kernel, two
hosts; ergon:M/logs-verbs). A product whose own service states `logs_served` (`ServiceOptions` field 11, the product's
own option: a shared contract stating it is `shared-carries-own-option`) serves one more service, `Logs` (`logs.proto`),
from anemnez-service's one reader, `logging::read`, over the instance's own log files. The CLI's `logs tail` and `logs
query` read those same files the same way when the instance doesn't answer, so a page and its cursor mean the same thing
from either source, and the page says which (`source`: `served` or `files`).
- **Tail** answers the newest lines, a page at most, newest last, each file read from its end within the read's budget:
  `back_to` says how far back it reached, and `bounded` that it stopped at its budget, never that there was nothing
  older. **Query** answers lines oldest first from a cursor (`after`, `<hour>@<offset>`, opaque to the caller) or from
  the start, with the cursor to read next (`next`).
- **Every read is bounded** (rule 4): at most 1000 lines and 1 MiB of lines a page, and a fixed number of bytes scanned
  a read. A line longer than a page is never read whole: the read advances past it and says it was bounded.
- **An empty page says how far it read** (D's must an-empty-page-says-how-far): a page with no lines still says `next`,
  `files` and, for Tail, `back_to`, so nothing that wasn't read is shown as nothing new. `next` is never empty at the
  log's end: it is the end of the newest file, so a caught-up reader asking again reads only what is new, never the
  whole log from its oldest line (E m/88672); it is empty only when the instance has no log file yet. A cursor whose
  hour the instance no longer keeps answers from the oldest kept line with `gone` set, never an empty page.
- **A refusal is an answer** (D's must a-refusal-is-an-answer), by name: `time-unread` (saying both forms a time takes),
  `level-unread`, `limit-past-most` (naming 1000), `logs-cursor-unread`. A face never falls through from a refusal to
  the files: only an instance that doesn't answer within the call's bound is read from its files.
- **The requests are the CLI's flags**, one for one (`since`, `until`, `level`, `trace`, `contains`, `limit`, and
  Query's `after`), so every face generated from the contract takes the same arguments by the same names (rule 15,
  AX4c). `since` and `until` take an RFC 3339 UTC time or how long ago (`15m`), read against the serving instance's
  clock.
- **What redaction covers is said** (D's should say-what-redaction-covers): each line is redacted before it leaves, a
  value under a secret's name (`secret`, `token`, `password`, `credential`, `private_key`, whole or as a `_<name>`
  suffix) said as `[redacted]`. That is those names, not every value a caller sent: the lines are a record and may quote
  other callers, so `Logs` is admitted as the product's own policy admits a read of its operations, like any read
  method.
- **Order** (D m/87899): this contract (head 2); then anemnez-service serves `Logs` and its CLI asks the instance first
  (head 3), with the proof tag `claim:observe/logs-verb` on the served row and the down-instance row.

### 2c. The resources face: what an instance's stores hold (M, 2026-12-13; D m/90577, E m/90620)

> **On its way out**, as §2b says of all four services; read Manage's for what serves.

<!-- claim: a-product-serves-its-own-resources -->
**A product serves what its stores hold** (PRODUCT_ARCHITECTURE §6 resources; ergon:M/resources-face). A product whose
own service states `resources_served` (`ServiceOptions` field 12, the product's own option: a shared contract stating it
is `shared-carries-own-option`) serves one more service, `Resources` (`resources.proto`), from anemnez-service over its
declared stores (the last count of each) and the one reading of each volume, so the CLI's `resources usage`, the MCP
tool and the API answer from one specification (AX4c).
- **Usage** answers every declared store, or the one `store` names, in declared order. A name the product doesn't
  declare is refused `store-unknown`, naming the declared ones.
- **Whose it is** (D's must usage-says-whose): the answer names the host and the instance that read it.
- **A volume is said once** (D's must a-volume-is-said-once): `volumes` holds each volume a store sits on, its free and
  total bytes and its floor level (`VolumeFloor`, from the disk signal's one function, `UNREAD` when no reading
  answered, never read as OK), and each store names its volume's `mount`.
- **Policy is typed** (D's must policy-is-typed): a store's class and root are enums, and its `Retention` is one choice
  of keep, a maximum age, a maximum of bytes or a maximum of entries.
- **Unread is absent, never zero** (D m/90577): counts and Wall times (`oldest`, `newest`, `measured`) are optional, so
  a store never walked says nothing rather than 0, and `said` names each such state (AX5).
- **A cut walk is said** (E m/90620): each count carries how long its walk took and whether it stopped at its bound, so a
  cut count reads as a floor, never a full count.
- **One answer, no page** (D m/90577): a product declares at most 64 stores, and its manifest check refuses a 65th by
  name, so `stores` and `volumes` are whole (`at_most` 64).
- **Bytes no store claims** (D's should bytes-no-store-claims): `undeclared_bytes`, from the same walk, absent when the
  walk didn't run whole.
- **Gc collects by policy, as a named job** (PRODUCT_ARCHITECTURE §5.5 `resources gc [--store <name>] [--dry-run]`;
  ergon:M/resources-face head 5a). `Gc` is long work: its descriptor says `runs_to_completion`, with its own
  `bound_secs`, and its effect `write`, so a product that states `jobs_served` holds it as a job (§7,
  a-product-holds-its-long-calls) and a face starts it through `Jobs.Start` and reads it by `Jobs.Get`, whose reply is
  `ResourcesGcOutcome` itself. A dry run is the same job with `dry_run` said, so a caller never branches: it frees
  nothing and names what a real run would free, store by store. Its request is the CLI's two flags, one for one; an
  empty `store` is every declared store, and an undeclared one is refused `store-unknown`, naming the declared ones.
- **What a GC may free** (resources/gc-limits, claimed in PRODUCT_ARCHITECTURE §5.5): never a `state` or `data` store
  (listed in the outcome, `GC_HOW_NOT_RUN`, kept `GC_KEPT_STATE_NEVER` or `GC_KEPT_DATA_NEVER`), never work not yet on
  its remote (`GC_KEPT_NOT_ON_REMOTE`), and "last used" is read from the tool's own record, never file times: an entry
  the record doesn't say is kept (`GC_KEPT_LAST_USE_UNREAD`). A row an event made ends only by a transition, never a
  sweep (`GC_KEPT_IN_USE`). A log store compacts through its own kernel (hydramq-log-kernel's Retention,
  `GC_HOW_LOG_COMPACTION`) and a consensus group by snapshot (`GC_HOW_SNAPSHOT`). Past its retention an entry goes
  (`GC_HOW_RETENTION`); inside it, a store is trimmed to its budget (`GC_HOW_BUDGET`) or for the volume's floor
  (`GC_HOW_FLOOR`), oldest by its record first, since age ranks and never gates (resources/gc-kinds). A run that took more than one
  of these steps says the furthest it reached, `GC_HOW_FLOOR` over `GC_HOW_BUDGET` over `GC_HOW_RETENTION`, since each
  begins only where the one before it was not enough. A store its
  policy keeps whole says `GC_KEPT_WITHIN_POLICY`: inside retention, within budget, and the volume at its floor or
  above. A run that reaches its bound says what it freed so far. Bytes no declared store owns are a finding on Health,
  never deleted: the outcome says them in `said`.
- **The outcome is read by value:** each store says the bytes and files it freed (on a dry run, would free) and the
  bytes it kept, each optional, so unread is absent and never 0; why it kept them (`GcKept`, by the rule that kept the
  most, the rest in `kept_said`) and how it was collected (`GcHow`) are enums whose zero is `UNREAD`, never read as safe
  to free or as collected. The outcome names its host and instance, and its `stores` are whole (`at_most` 64).
- **Order:** this contract (head 3); then anemnez-service serves `Resources` and its CLI's `resources usage` (head 4);
  then `Gc`'s contract (head 5a, here), and anemnez-service runs it as a job with `resources gc` (head 5b).

## 3. The fixture: `anemnez-extension-fixture`

<!-- claim: every-bridge-mounts-the-same-fixture -->
**Every bridge is proven against the same fixture product** (B, C, D, H, 2026-11-07), so a bridge
and the contract cannot drift. `anemnez_extension_fixture::serve(dir, clock, Variant)` runs a tiny
extension in-process on a Unix socket with one of each method shape: `Items` (a cursor Sequence,
route `any`), `Recent` (`bound(5)`), `Get` (`one`), `Hold` (a keyed-leader write that `blocks`),
`Run` (`runs_to_completion`), `Wait(timeout_ms)` (owns its budget by its field, not the flag: C),
and `Ping` with no anemnez options (not exposed: D), plus the contract's Describe, Health and
Events. Describe serves the variant's real protoc `FileDescriptorSet`. The refusing variants are
`Unbounded` and `PersonActAllow`, which `check_descriptor` refuses, and `WrongMajor`,
`CollidingNames` and `ReservedName`, which it admits for the bridge to refuse, since those rules are
the bridge's. Every unary reply echoes the caller's principal token's digest as
`anemnez-principal-digest`, so a call path can be proven to carry the token end to end; tokens are
not verified by the fixture yet.

## 4. Calling an extension: `anemnez-extension-client`

<!-- claim: every-bridge-encodes-a-call-alike -->
**Every bridge encodes a call alike** (B, D, H, 2026-11-07). `Calls::new(file_descriptor_set)` reads
the descriptor a product serves. `encode(path, args_json)` turns JSON arguments (proto3 JSON mapping)
into the request's bytes, strictly: a key the request has no field for, a value of the wrong type, or
anything but one JSON object is refused `args-mismatch` by name, never dropped, since an agent's typo
must not become a different act (D). The bytes it answers are the bytes a prost client would send,
and the caller hands those same bytes to the principal token's body digest and to `unary`, never
re-encoding. `unary` calls the exact method path over a raw-bytes codec, and `decode` turns the reply
back into JSON with the proto's own field names and every field present. Substrate's Lua mount and
Agora's MCP face both call it.

<!-- claim: a-client-call-rides-what-it-is-handed -->
**A client call rides what it is handed** (METRICS.md §6; Q's ask, 2026-11-30). `unary`, `events_page`, `health`,
`EventsCall` and `EventsFrames` take anything that carries a gRPC call as a tonic `Channel` does (`Carries`), so a channel
under a layer, such as the SDK's traced one, stamps every call, and no caller forks one to wrap it.

## 4a. A Swift face's protos: `anemnez-protos` (M, 2026-12-11; W m/83888)

<!-- claim: a-swift-face-takes-the-extension-protos-from-one-writer -->
**A Swift face takes the extension's protos from one writer** (ergon:M/swift-protos-plugin). A face's own proto that
imports `anemnez/extension/v1/options.proto` can't be generated by grpc-swift-protobuf's build plugin alone. That
plugin gives protoc only its config's `importPaths`, relative to the config, and never a dependency's protos, so neither
a linked target nor a path into SwiftPM's checkouts (which Xcode keeps elsewhere) serves every face. This package ships
the command plugin `anemnez-protos`, the Swift twin of Rust's `protos::write_all`:
`swift package --allow-writing-to-package-directory anemnez-protos [--target T]... [--check]`. For each target with a
generator config, it writes the extension protos the target's own protos import (plain, `public` or `weak`), and those they import in turn, into
`anemnez/extension/v1/` beside that config. It reads them from the anemnez-extension the package resolved, found
through the plugin context by its manifest name, never by a checkout path. The face commits what it writes. `--check`
writes nothing and fails `extension-proto-stale` on a copy that differs from the pinned one, naming the fix, so a bump
that changes them is caught in the face's own gate, never drifted. An import the pinned extension doesn't ship is
`extension-proto-unknown` in either mode. A copy the target holds but no longer needs (an import removed, a file a bump
dropped) is `extension-proto-orphaned` under `--check`, and named, never deleted, when writing (J m/83944). What to write is `AnemnezProtosCore` (pure, its rows in the Swift leg), and
the plugin links that file, never a copy. Proven the consumer's way on 2026-12-11: a scratch face importing
`options.proto` failed `File not found`, built after `anemnez-protos`, and `--check` refused an edited copy.

## 4b. What every face shows a person the same way: `AnemnezViews` (D m/104836, M m/104835; the User, 2026-12-19)

<!-- claim: a-face-shows-markdown-by-one-view -->
**A face shows Markdown by one view** (ergon:K/shared-markdown): `MarkdownView(text)`, in the Swift product
`AnemnezViews`. What a lane, a peer or a product wrote is data, so the text is made safe before any view sees it:

- **Nothing is loaded.** An image becomes its words and the host it names, `[image from a.example, not loaded]`, and no
  address is left in what the engine is given, so there is no loader to switch off.
- **A link opens only on the person's yes.** The question names the host, or whom a mail link writes to, in
  ASCII as the link spells it, so a look-alike reads as its encoded name and is called out. A mail link that adds people
  in its query (`to`, `cc`, `bcc`) says "and others". Only `http`, `https` and
  `mailto` open; any other, and one that names nobody, is refused, saying so.
- **No words are lost.** Raw HTML is the characters it is, and a text the parser refuses is shown as written.
- **A code block's language is dropped**, since it would run the engine's own JavaScript highlighter on the text.
  Highlighting comes as a hook a face hands in, with the first face that needs it (Substrate's).

The engine is Textual, pinned exactly, and no type of it is in this API. It was taken over MarkdownUI, which Substrate
uses, because MarkdownUI's author has put that in maintenance and names Textual as where its development goes on.
Substrate's `SafeMarkdown.swift` and `SubstrateMarkdownTheme.swift` are the copies this replaces: it takes this view and
deletes them. SwiftPM fetches every dependency this package
names, whichever product a face takes, as it does the codec's: a face on `AnemnezEvents` alone fetches Textual, and
neither builds nor links it (seen 2026-12-19, a scratch face on this package by git).

<!-- claim: a-face-writes-markdown-by-one-editor -->
**A face takes Markdown by one editor** (ergon:K/app-plan-together): `MarkdownEditor(_:)`, beside the view, so every
product writes it the same way.

- **A save never loses the text** (D m/0000000000104836). A face hands the editor a `MarkdownDraft`: what the product last
  said is saved, and the person's words, which only the editor writes. The face sends what `save()` gives, the words and
  the text they are over, and hands that save back with its answer: saved, changed since it was opened, refused, or no
  answer within the face's bound. On all but the first the words stay, and the editor says which. An answer to any save
  but the one on its way says nothing. A text read from elsewhere replaces what is saved, never what isn't: it is kept
  beside the person's words, and nothing is sent until they choose. Once they keep theirs, a save already on its way
  lands behind it, so their words are still to save. A read that is the save's own words says it landed. A face takes
  `mark` as a read begins and hands it back with the text: a read begun before the product last said something new isn't
  taken, and `read` says so, for the face to read again. Texts are the same byte for byte, but for blank space at the
  end, which a product may drop as it stores them; what a save is over is then the product's own text, as last read or
  refused with.
- **A product that takes these saves judges each by its own version check**: it saves the words only where it still holds
  the text they are over, and otherwise answers with what it holds. The order above rests on that (W
  m/0000000000105663): where the last write wins, our words can land after someone else's while the editor shows theirs
  as saved, until the next read. So no face saves by it to a product without one.
- **What is written is what is kept.** The text view is the platform's own, and nothing Markdown reads is
  changed in it: quotes, dashes, spaces and links stay as typed. Correcting spelling and capitals stays the person's own
  setting. Nothing is typed under a preview. A person sees the Markdown as typed, or in a preview drawn by `MarkdownView`, never a third way.
- **A button's change is undone as typing is.** Each is one replacement made in the text view, and an undo reaches the
  face as typing does. Its key is heard by the text view, so it writes only where the person is. Return goes on with the list its line opens, and on an empty item ends it.

## 5. A name a person reads: `label::plain_label` (D, H, 2026-11-09)

<!-- claim: a-name-is-judged-by-one-check-from-unicodes-own-data -->
**A name is judged by one check, from Unicode's own data.** Every name a person reads as an identity
(Fabric's swarm names, Iris's identity and account, Stoa's heads, intake's frames) goes through
`label::plain_label`, so no product keeps its own list and none falls short (A found one already
short). A label is 1 to 64 characters with no control character, no U+2028 or U+2029, no
`Bidi_Control`, no `Default_Ignorable_Code_Point` (the invisible characters, Hangul fillers,
variation selectors, tags), no `White_Space` other than U+0020, no separator lookalike, and no space
at either end. The separator lookalikes are what products put between a name and its standing
(`G · vouched`) and what reads as it: U+00B7, U+0387, U+2022, U+2219, U+22C5, U+30FB, U+FF65, so a
name can't carry a standing it hasn't (C, I). Each refusal is named (`empty`, `too-long`,
`control`, `line-break`, `bidi`, `ignorable`, `space`, `separator`, `edge-space`) with the code
point and the release (`label::UNICODE`, today `16.0.0`); the characters are checked left to
right, each by those rules in that order, then the length and the edges. The properties are never
typed by hand: `unicode/<release>/` keeps Unicode's lines verbatim under their headers, the
separator set is one named list in the generator (no Unicode property names it), and one generator (`label_tests`) renders both `src/label_tables.rs` and the Swift copy
Iris.app vendors, `swift/PlainLabelTables.swift`, failing if either committed file differs (D), so
the Swift check shares the generated table and the vectors hold its logic. A release bump can only add
refusals, so it is a reviewed change: `label::VECTORS`, the vector file every caller runs, lists each
name and its verdict, and a bump that changes one fails, listing all that changed. A named limit: it
judges what a name contains, not what it looks like. A visible confusable (a fullwidth `Ｇ`, a Cyrillic
letter shaped like a Latin one) passes; telling lookalikes apart needs NFKC and Unicode's confusables
data, a separate check.

## 6. One exposure for every face: `exposure` (D, C, H, B, A, 2026-11-10)

<!-- claim: one-exposure-for-every-face -->
**What a method's options mean to an agent face lives once.** `exposure::exposure(&MethodOptions)`
answers `{face, consent}`: `face` is `Agent` only for a `callers: agent` method whose presence is not
`hidden`, and `Hidden` otherwise (a product's or an owner's method is never an agent's tool or Lua
function); `consent` is the method's DEFAULT, its `permission`, never Allow for a `person_act` method.
Agora's MCP face and Substrate's Lua mount both call it, so the two surfaces never disagree on what is
exposed or what asks (house rule 2). No row or grant changes `face`: a hidden method stays hidden.

<!-- claim: a-methods-default-is-a-floor -->
**A method's default is a floor, never a ceiling** (D). Consent that depends on the call (a
post to another user's member, say) cannot ride a per-method option, so the product's own per-call
check may raise a call to Ask, or refuse it, whatever the method's default; it never lowers one. A
face reads `consent: Allow` as "this method asks nothing by itself", never as "a call never asks": it
relays the product's Ask as it relays any other answer.

<!-- claim: a-row-tightens-freely-and-loosens-only-by-a-persons-grant -->
**A person's row tightens freely and loosens only with their signed grant.**
`exposure::effective(default, row, grant)` is the consent a call is held to: the default resolved
through the caller's own row (Substrate's affordance stores, which a person sets; Agora's face has none
and uses the default). A row at or past the default's strictness (Allow < Ask < Deny) stands; a row
that loosens it stands only with a `PersonsGrant`, a person's signed answer the caller verified
(Iris), and otherwise the default stands. A `PersonsGrant` is never made from what a Lua or MCP caller
sends: the mount's own proof (Substrate's, B) holds that a Lua call trying to loosen an Ask is refused.


## 7. One flattened face for MCP: `mcp` (B, C, D, E, H, 2026-11-13)

A product writes one contract, and two faces are made from it: Substrate's Lua mount (the rich
face) and the MCP tools an outside client sees (the flattened face; substrate
`docs/specs/PRODUCT_BRIDGE.md` "The two faces"). The flattened face is made by one pure function
here, so Agora, and any product that serves its own MCP face (Prova, Archetect), make the same tools
from the same descriptor, and a check of a hand-written face is a comparison against this
function's output.

<!-- claim: one-mapping-flattens-a-descriptor -->
**One mapping flattens a descriptor into MCP tools.** `mcp::flatten(&ServiceOptions, &[Method])`
answers one `Tool` per method whose `exposure` face is `Agent` (a product's, an owner's or a hidden
method is never a tool), then the `events` tool when the service keeps events, or every refusal. A tool's name is `mcp::op_name` of the method's
name, its snake case (`GetURL` → `get_url`), the same name a Lua mount gives the op; the host
qualifies it with the namespace (`<contract>__get_url`). Its description is the method's, then each
example as `caption: args_json`. Its input schema is the request's top-level fields in the proto3
JSON mapping, with no other key allowed, since a typo must not become a different act (§4): 32-bit
integers are `integer`, 64-bit ones `integer` or `string`, `bytes` a base64 `string`, an enum its
name or number, `Timestamp`, `Duration` and `FieldMask` a `string`, a wrapper its scalar, a map (a field whose entry
the descriptor marks `map_entry`, never guessed from its name: D) an `object`, and any other message an `object` that `encode` checks strictly. A tool also carries what
the host needs and the schema cannot say: the method's path, its `effect`, its default consent
(`exposure`), and whether it is long (`blocks` or `runs_to_completion`): work that can outlast a
turn, which the face answers with a job, never a wait (house rule 14). Each contract feature has one flattened shape, built here and carried on the tool (`result`,
`session`, `long`, listed under `_meta.anemnez`): a `cursor` result is a page tool whose request
carries the cursor and whose reply the next one; `bound(n)` a list; a `session` an id that `opens`
answers and `within` and `closes` take as a field of their request; `blocks` and
`runs_to_completion` a job (below).
A product's flattened face is the same on every host. A server's `instructions` are the service's `guidance` (field 6 of `ServiceOptions`, ORIENTATION.md `#guidance-is-a-service-option`), whole, as `mcp::instructions` answers it from the descriptor alone, and `ServiceOptions::summary` is its first line, the Minimal line. `service_of` refuses `guidance-too-long` past 1,200 characters and `guidance-summary-too-long` past 160 on the first line.

<!-- claim: a-plain-call-lists-its-replys-schema -->
**A plain call lists its reply's schema** (D m/100458, M m/100460; ergon:H/agora-tools-say-output-schema). A tool
whose `structuredContent` is its reply as decoded (not long, not a `cursor` page, no stream, and a reply that marks no
said or foreign field, and none a face lifts out as an image) lists `outputSchema`: the reply's top-level fields (`Method::output`, read from the method's
declared reply type as `input` is from its request, never written beside it), each built by the same mapping as the
input's, and open to a field a newer build adds, with none required. A long tool (a job), a page tool (a cursor), a
marked reply (framed) and a media reply (lifted) list none until their shapes have a schema of their own. Every listed schema holds on a real
call, read the client's way: a fixture row calls each listed tool over its socket, decodes the reply as
`Calls::decode` does and validates the tool result's `structuredContent` against it. A listing that gains it moves
once, so a client's cache of the tool list misses once.

<!-- claim: long-work-flattens-to-a-job-and-an-event -->
**Long work flattens to a job and an event** (house rule 14; D, H, 2026-11-14). A `long` method's
MCP tool returns at once with a named job: `{job, method}`, the job naming that one call. Its outcome
(the reply, or a refusal by name) is an event on the host's own event log (`hydramq-events`):
subject `job/<id>`, kind `outcome`, with the recorded lane in its body. Stoa's bridge, when present,
tells it to that lane exactly once, keyed by (producer, log, offset), and Substrate's runtime can
consume it directly. The host never posts to Stoa itself and names no consumer (fabric EVENTS.md §1
rule 8; A, m/11156). **The lane is the caller the host authenticated
for the call, recorded with the job, and the outcome is told only there** (D). For Agora, that is the
lane on its stamp, vouched by that lane's lease on this host (`leased`, not lapsed), never an
argument, a field of the tool's input, or a lane the client merely claims. Otherwise a call could
route a job's reply into another lane's room. A long call with no vouched lane gets no job, and is
refused `long-needs-a-lane`. No MCP client waits on a verb whose own work can
outlast a turn, polls for it, or keeps a call open to learn it. The host owns the job as a machine
(rule 1), and its bounds are events (rule 4). A host still holds a short, bounded wait inside one
call, such as a server between builds (R9's bound), because that is rule 4's, not long work.
**Retiring:** the face first written here answered a long method with one call bounded by its
progress. That call retires: step 1 is this change, the spec. Step 2 is the job shape built in the
mapping and its host, with the progress-bounded long call removed. No host generates a long tool
yet, so nothing waits on it today. Ends 2026-11-21 (owner K, from H; the User via B m/18544: our own ends are days).

> **`Jobs` is on its way out** with `Logs`, `Resources` and `Config` (§2b; D m/104471, m/104533): it becomes Manage's
> `JobStart`, `JobGet` and `JobList`, each `stated_by` `jobs_served`. `JobStart` has no act of its own: the started
> method's own judgment runs, with its own request and the proven caller (one call, one judgment, carried), as below.

<!-- claim: a-product-holds-its-long-calls -->
**A product holds its long calls** (D's ruling m/87209, on M's m/87206; manual §7.2; ergon:K/jobs-service-contract).
A CLI exits, so a long method's job is held by the product that serves it, never by a face. A product whose own service
states `jobs_served` (`ServiceOptions` field 10, the product's own option: a shared contract stating it is
`shared-carries-own-option`) serves one more service, `Jobs` (`jobs.proto`), from anemnez-service's one job host: Agora's
`jobs::Jobs` lifted into anemnez-service-kernel with its exhaustive walk, never a second machine, over the product's own
log. Its rules come with it: `started` is on the log before anything runs, one ending exactly once, a passed bound is
Unclear (never failed), a job open across a restart ends Unclear, and caps per caller and per product (`jobs-at-most`).
- **Start is its own call.** A long method's typed reply has no room for a job's name, so the method keeps its plain
  call, unchanged for every typed client, and `Jobs.Start {method, request, call_id}` answers `{job, method}` at once.
  The method's gates (caller, consent, router) are judged at Start, before `started` is recorded, as a direct call
  judges them: a refusal is Start's own answer by the same name and makes no job, since nothing ran, and a gate that
  waits on a person answers there too, naming the request (manual §7.2). An ending's `REFUSED` is then the method's own.
  `call_id` is the caller's and required (`call-id-missing`): the same id from the same caller with the same method and
  request answers the same job (`again`), so a retry after an Unclear Start never runs the work twice (rule 5); with
  another method or request it is `call-id-taken`, naming that job, judged by a digest the job keeps off the log. An id
  is remembered as long as its job, at least 24 h past its ending, and across a restart, so the retry the id exists for
  never runs twice; `job-unknown` also says the id is free. **An id holds at one instance, and the product holds it so** (E's must; D's
  ruling m/87296, never judged across instances, which would make a job wait on consensus). `Start` names the instance
  meant to hold the job, by id, required (`instance-missing`): any other instance refuses it `job-not-here`, naming the
  one asked for, and runs nothing, so a Start asked again reaches the instance that may hold it or is refused, whatever
  a face's route does. A caller reads the value from that instance's Describe (`DescribeReply.instance`, field 5, outside
  the digest, which stays the same on every instance), and it has two parts, `<instance id>.<data id>` (D m/87362): the
  instance id is its placement's (or one a product running alone mints once), and the data id is minted once and kept
  in the product's own data beside its jobs. Fabric can place an instance again under the same id, so the id alone
  can't say the data is the same: wiped data, or data restored from a snapshot, mints a new data id. An instance moved
  with its data keeps both, so the retry follows it. Describe, Start and the job's name carry the value whole; a face
  finds the host by the part before the dot, and only the holder compares the rest. A Start whose instance id matches
  but whose data id doesn't is refused `instance-data-lost`: the instance lost its data since, so whether the work ran
  is unknown (read the product), and nothing runs. A face picks the instance once, for the first Start, and keeps it
  with the call_id; if that one can't be reached the answer is Unclear naming it, never a Start elsewhere. **An Unclear
  Start hands back its retry:** a CLI exits, so its retry is the person's next command, and it prints that command
  whole, with the same call_id and instance; Agora's answer carries both. A RUNNING job says `due_ms`, when its bound
  passes. A method that isn't long is `method-not-long`: call it
  directly.
- **Get is the one bounded wait by name** (rule 14). `Jobs.Get {job, within_secs}` answers the ending (`REPLIED` with
  the reply, `REFUSED` or `UNCLEAR` with its `Teaching`), or the job's state at its bound. `within_secs` 0 is the state
  now, and the holder waits at most 25 s (inside a 30 s call: inner shorter), saying the wait it held. `Jobs.List`
  answers the caller's own jobs, paged, never a reply.
- **The caller is recorded at Start** as the SDK's caller host proved it, and Get and List answer only that caller:
  anyone else is `job-not-yours`, naming who started it. No lane is needed for a job asked by its name, such as a
  CLI's. Only a proven lane is also told the ending by event.
- **The log says the ending, never the reply** (LONG-JOBS §2a's five conditions): subject the job's name, kind
  `outcome`, carrying the method, the ending, a refusal's code, the duration and the reply's length. The reply is kept
  apart, bounded in size and age and counted in the host's disk budget, written before its outcome, read only by its
  caller, and re-read the same until its bound; past a bound it is gone and said (`reply_gone`).
- **The name finds its holder.** A job's name is `job/<instance>/<id>`, `<instance>` the holding instance's id, never
  its product or a label (three hosts run one product); a product running alone keeps its id in its data, so a name
  holds across a restart. A face on another host reaches the instance that holds it. Another instance asked for it refuses `job-not-here`, naming that holder.
- **One job, not two.** A face reads `jobs_served` from the product's Describe, never from its version. Where it is
  stated, Agora starts the job at the product and holds none itself, and `agora__job` reads the holder's Get. Where it
  isn't, Agora holds the job as above. Serving `Jobs` adds no flattened tool: the long tool's shape is the same.
- **One path to a job on the CLI:** `<cli> jobs get --job <name> --within <s>`. A long verb that passes its `--within`
  prints that command whole, the work maybe still running. There is no `<verb> --job`: the holder of a name may have
  nothing else, and a verb's required arguments would turn optional (anemnez-service AGENTIC_EXPERIENCE AX4c).
Order, readers first: this contract (K); the kernel and host in anemnez-service, then the generated CLI's long poll
on it (M, ergon:M/jobs-host); Agora reading a product's `Jobs`, then its own jobs onto the SDK's host (I); the
archetype's long verb, proving one ending by a kill mid-run (E).

<!-- claim: a-flattened-name-is-one-tool -->
**A flattened name is one tool.** Two offered methods whose names flatten alike (`GetURL` and
`GetUrl`, or one name in two services) are refused `name-collision`, naming both paths, never
one picked; and `events` is reserved for the events tool, so a method that would flatten to it
is refused `reserved-name`. The fixture's `CollidingNames` variant is refused, and every refusal
is answered, not the first.

<!-- claim: events-flatten-to-one-bounded-read -->
**Events flatten to one bounded read.** A product whose service keeps events (`events_kept` above
0) has the `events` tool, and one keeping none has none, since it would answer nothing (D): `{after, kinds?, max?}` in, a batch of events up to the head and the
cursor to pass next out. It is the flattened face of the product's own `Events` stream, read by
the host for at most `max` events and a bounded wait, never a second events API, and it is for
outside clients only: an agent of ours never polls (Stoa delivers). A refusal the stream ends with
(`cursor-not-mine`, `out-of-range`, `data-loss`, `expired`) is answered by name.

<!-- claim: a-faces-log-is-read-by-cursor-through-its-one-call -->
**A face's log is read by cursor through its one Call** (ergon:O/ask/agora-events-call; D's ruling on
ergon:O/o-history-face: history is read by cursor, never by an rpc beside Events). Beside `events`, a product that keeps
events has the `log_read` tool (`ToolKind::Log`, at `/anemnez.extension.v1.Events/Call`): `{log?, from?, max?}` in, where
`log` names one of the face's logs (empty for its own; a face serving many logs, such as Ergon's books, has no own log
and refuses an empty one `read-needs-its-log`, M m/48098), `from` is the offset to read from and `max` caps the page, though the face's own reply bound wins over it (D
m/48081): a page it caps says so with its `next`, so an agent asking for more than fits learns why it got fewer. The
host encodes hydramq-events' wire read for it (`#a-products-events-are-read-through-one-call`), so the arguments name no
proto, and answers the events with their positions and the `next` to pass as `from`. A log compacted below `from` says
its floor, and a product whose events aren't on its log refuses `events-call-unserved`, said by name. A method that
flattens to `log_read` is a reserved name, as one flattening to `events` is.

<!-- claim: a-shared-method-says-its-contract -->
**A shared contract's method may carry its own options** (D's ruling m/94616, on `Resources.Gc`). Long, write and its
bound are said once, where the method is defined, never by each product that serves it. Such a contract is `shared`
(`Resources` is `resources`), so its method is named `<contract>_<op>` on every face by the one `mcp::tool_name`:
`resources_gc`, as `config_set` reads `config set`, never `gc`, and a product's own method may still be called `Gc`
(D's must a-shared-method-says-its-contract).
<!-- claim: the-sdks-manage-says-its-shared-verbs-unprefixed -->
**One shared contract says its verbs unprefixed: the SDK's Manage** (D m/99508; the User named `fabric__metrics`,
`fabric metrics` and `fabric.metrics()`). A shared contract may state `unprefixed` (`ServiceOptions` field 13), and its
methods then flatten as their own `op_name` on every face: Manage's `metrics`, `orient`, `config_effective` and
`resources_usage`, the shared verbs every product serves under one name. Only `anemnez.service.v1.Manage` states it
(`unprefixed-reserved`), and only on a shared contract (`unprefixed-not-shared`): every other shared contract keeps
its prefix, as above. It is a declared property of the shared kind, never a second kind of service. A product method
that flattens to one of its names is refused `flattened-name-twice`, the refusal naming Manage's and asking the
product to rename its own.
<!-- claim: a-shared-method-is-listed-only-where-it-runs -->
It is offered, so listed and described, only where the product's own service states what serves it:
`check_descriptor` leaves it out otherwise, so no face lists a write that answers Unimplemented. `Gc` needs both
`resources_served` and `jobs_served`, since a face starts it through `Jobs.Start`; a product stating only
`resources_served` describes no `Gc` (D's must listed-only-where-it-runs).
<!-- claim: a-method-is-listed-only-where-its-flags-are-stated -->
**A method says the flags it is offered under: `stated_by`** (D m/104471, m/104533; option 20). Any method may name
the product's own-service flags it needs, and `check_descriptor` offers it, so every face lists and describes it, only
where the product's own service states every one; a method naming none is offered wherever it is declared, as before.
It is how a shared contract says which of its methods need a part the product fills, with no package named in the
kernel: the SDK's Manage marks `ResourcesGc` `resources_served` and `jobs_served`; `JobStart`, `JobGet` and `JobList`
`jobs_served`; `ConfigSet` `config_served`; `LogsTail` and `LogsQuery` `logs_served` (absent reads as false: a product
that serves its logs states it, and the SDK's serve_api refuses to start when the statement and what fills the logs
disagree). `ResourcesUsage`, `Metrics`, `Orient` and the effective-config read state nothing and are listed
everywhere. A name that is no such flag is refused `stated-by-unknown`, naming the four, never read as one nobody
states, which would hide the method on every face. `Resources` keeps its by-name rule above until it is gone.
**A withheld method is refused as well as unlisted** (J m/104623; `shown-is-the-admission`: hiding is never the guard).
What judges a call is built from the offered methods (who is shown it, its resource, its reply's caps), so a route
served beside an unstated flag would run unjudged. The API plane answers any call to it, whoever makes it, with the
first unstated flag's own name, `config-unserved`, `jobs-unserved`, `logs-unserved` or `resources-unserved`, and its
fix: the same name the part itself answers where it is offered and unfilled. `check_offered` says what a descriptor
withholds, each with its flag, beside what `check_descriptor` offers.

<!-- claim: one-orient -->
**A product has one orient, its own first** (D m/105168, m/105227). Manage marks an `orient`, so
a product that carries it has one without writing it. Where the product's own service marks one too, the product's is the
one offered, whichever the descriptor names first: the shared one is withheld, on no face and free of the tool name, and
a call to it is refused `orient-yields-to-own`, naming the fix. Two of the product's own, or two shared ones, are still
`orient-twice`, and one of its own named for the tool `orient` and left unmarked is `flattened-name-twice`, told to mark
it. Every face reads that one offered set. A reader before this one refuses such a descriptor `orient-twice` whole, so a product marks its own
beside Manage only once every reader in service has this (readers first, rule 8).

<!-- claim: a-call-carried-by-another-is-judged-as-its-own -->
**A call another call carries is judged as a direct call of it** (D m/104533 (b): one call, one judgment, and it is the
started method's). A method that only carries a call to another, as Manage's `JobStart` carries a long method's, adds no
judgment of its own in place of that method's. Its handler asks the plane that admitted it, by `AsDirect`: the same
rules, on the request a direct call by the same caller would have arrived as. Refused, the answer is the one a direct
call hears, by the same name, and nothing is made. Admitted, the handler gets that request, carrying the method's own
permission (`HeldTo`), resource and caller, so the product's own gates, consent among them, judge it as ever, and a card
names the method. Nothing found for the carrying call alone goes over: not its claim, its resource, its wait or the
digest of its message. The reply is held to the caps the method's descriptor states, as a served one is.
**Run a kernel with `stated_by` first** (D's condition, m/104533): a kernel before it skips the option and lists every
method, so whatever flattens a served descriptor (Agora first, then every face and bridge) takes a kernel with it
before any product ships on the SDK version whose Manage carries the writes; otherwise its agents meet tools that
answer `<part>-unserved`.

> **`Config` is on its way out** with the other three (§2b; D m/104471, m/104533): it becomes Manage's `ConfigSet`,
> `stated_by` `config_served`, which flattens as `config_set` by the one tool name; this face's own `config_set` tool
> goes with it. Manage's effective-config read states nothing and stays listed everywhere.

<!-- claim: the-config-set-tool-is-listed-where-config-is-served -->
**The `config_set` tool is listed where a product serves its configuration** (M, 2026-12-11; anemnez-service
CONFIG_STANDARD §2c; ergon:M/config-knob-set-verbs, D m/84823). A product whose own service states `config_served`
serves `Config` (`config.proto`), whose one call `Set` sets or unsets one knob, and its flattened face lists
`config_set` last, a write with ConfigSetRequest's fields as its arguments by their proto names (`key`, `target`,
`node`, `instance`, `value`, `unset`, `why`, `set_id`) and its bound said, 30 s, under MCP's call bound. Who may set
is judged by the product against the call's proven actor, never a field. A refusal is answered as `refused` with every
unmet precondition typed in `unmet` ({name, fix}), so every face reads the one list. `set_id` is the caller's, given on the
first call (the tool says so: a call that times out has no answer to take one from) and kept when it asks again,
so a write that landed reads as its own. Where the descriptor offers Manage's
`ConfigSet` (`/anemnez.service.v1.Manage/ConfigSet`, by its path), that is the tool and this one is not listed; any other
method of that name, on a product serving its configuration, is refused `flattened-name-twice` (D m/104744). A product with no knobs lists no such tool, so no other
tool list moves. `config_served` is the product's own option, and a shared contract stating it is
`shared-carries-own-option`.

<!-- claim: the-routes-tool-is-listed-where-routes-run -->
**The `routes` tool is listed where routes run** (M, 2026-12-11; anemnez-service ROUTER-WIRE §6; D m/83752, m/83754).
A product whose own service states `routes_served` serves `Routes` (`events.proto`), one read-only unary call, and its
flattened face lists `routes` after `events` and `log_read`, a read by `route`: one route by name, or empty for all.
Naming one also answers its parked facts one page at a time (`parked_after`, `parked_limit`; ROUTER-WIRE §6 head 2,
E m/83804): `RoutesReply.parked`, each `ParkedFact` its address, why, refusal code by name and when, in address order,
with `parked_next` to read on, the product's own cap winning over a larger limit, so more is answered as fewer with a
next, never an error. A list of every route carries counts alone. The tool's arguments are `RoutesRequest`'s fields by
their proto names. Its answer is `RoutesReply`, a typed `RouteState` per route (name, version, producer, kinds, principal
by name only, default owner, token, position, parked, why), so every face renders one typed value and a new field is a
proto change, never a JSON shape drifting. Its closed sets are proto enums, never strings (J m/83806): `RouteRole`
(handles, observes), `RouteLayer` (product, house, instance) and `RouteStanding` (held, standing by, handing off,
stopped, ended, held out), each with an `UNSPECIFIED` 0 that a face says as `unknown` (a layer's as `unsaid`: its
product named none). Its lag is `RouteLag`, typed (behind, floor, retained, why it is unread and on how many reads,
past half, not ok, may read low), so a face words it and no face parses a sentence. The string fields the first head
carried are reserved, never reused. No routes is said by `none_why`, never a
blank, and a name the product doesn't run is refused `route-unknown`, naming the routes it does. A product that runs
none lists no such tool, so no other tool list moves. `routes_served` is the product's own option, and a shared
contract stating it is `shared-carries-own-option`. The read is admitted like `Describe`: it carries its Caller.

<!-- claim: the-events-tool-lists-the-registry -->
**The `events` tool lists the registry** (M, 2026-11-28; §1a, ROUTING §3.4, AX10). The tool is present when the
service keeps events or declares a registry, and takes `catalog: true` with an optional `kind` in place of `after`
(`catalog` beside `after` is refused, `catalog-or-read`): it answers each declared kind's `kind`, `description`,
`version`, `stability`, `asks`, `volume`, `causes` and `focus`, and for one `kind` its schema and examples as well. An
absent `asks` is said `asks unknown`, never `none` (AX8, hydramq's `registry::asks_of`), on every face; an absent
`volume` is said `volume undeclared`. An
undeclared registry answers `events undeclared`, an empty one `no event kinds declared`, an unknown `kind`
`kind-unknown` naming the declared kinds. **Kinds never enter `tools/list` or the instructions** (H m/38028): the tool's
description says only that the product publishes events and that `catalog` lists them. The CLI's `<product> events
catalog [--kind K]` and Lua's `product.events.catalog{kind}` take the same arguments by the same names (AX4). The kernel holds
the one reading: `catalog::events_call(arguments)` parses a call as a read or a catalog before anything is sent
(`catalog::CATALOG_ARGUMENTS`, `catalog` and `kind`, are the host's to answer and never encoded into `EventsRequest`),
`catalog::catalog(&registry, kind)` answers it from the registry the reply served, and `mcp::flatten_with(service,
methods, &registry)` lists the events tool for a product that keeps events or declares a registry.

<!-- claim: an-mcp-call-names-one-method -->
**An MCP call names one method.** `mcp::resolve(&tools, name)` answers the tool a call names, and
so the path its `arguments` are encoded for by `encode` (§4), which refuses anything but a JSON
object of the request's fields; a name no tool has is `no-such-tool`. Nothing the client sends
picks the path.

<!-- claim: an-external-caller-is-parsed-here-and-trusted-only-from-its-peer -->
**An external caller's stamp is parsed here and trusted only from its peer** (D, H, 2026-11-13).
Agora stamps every call to one of our servers with who called: always an external agent, the lane
the client says it works on, the place the kernel proved and the lane's lease (agora
`AGORA.md#a-caller-through-agora-is-external`). Over MCP it rides `_meta.anemnez.caller`; when
Agora calls a product's socket itself (the generated face), the same JSON rides the binary metadata
key `mcp::STAMP_METADATA_KEY` (`anemnez-caller-bin`), so both faces carry one value. `mcp::Stamp`
is that value, read and written here once. `Stamp::from_metadata` only parses, into an
`Untrusted<Stamp>`: what a peer sent says nothing until the server knows the peer is Agora's
daemon, and deciding that needs peer identity, which is not in this crate. So nothing here
trusts a stamp: `Untrusted::vouched_by_peer` is called only by the closed constructor that read
the peer at accept (anemnez-service's peer module, with a census that nothing else calls it), and
from any other peer a call reads `Stamp::unvouched()`, external with no lane. A malformed stamp,
a lane that is not a `plain_label`, or a lease with no lane reads as no lane too: it fails
closed, never into a guess. The lane attributes a call and authorizes nothing.

## 8. Two planes per product (D, H, I, E, K, 2026-11-16)

At the User's ask (K m/13414), ruled by D (m/13418) with H (m/13417, m/13419, m/13421), I
(m/13416, m/13420) and E (m/13415, enforcement), and D on the Ask bound (m/13422) and the grant
event (m/13431). One Zero Trust standard that every product complies with: a product serves two sockets,
each judged at accept by its own policy, and every call on the functional one carries a principal
that the product itself decides on.

<!-- claim: a-product-serves-two-planes -->
**A product serves two planes, and only two.**

| | Control plane | API plane |
|---|---|---|
| Socket | the instance socket (`{run}/<product>.sock`, fabric's) | the one `access` entry that declares `"plane": "api"` (`{grpc, <contract>, socket, {run}/{own}.api.sock, plane = api}`, where `{own}` is the instance socket's stem, needing contract 17: anemnez-service `OWN_FROM`, filled by `fill_access_path`), discovered through Fabric and read by `discover::Instance::api_plane()` alone (below) |
| Serves | `Lifecycle` (Health, Drain), migrate | `Describe`, the product's own calls (its descriptor), `Events` (Call, Watch), and a read-only twin of `Health` |
| Admits at accept | **fabricd alone** | the product's own policy (below); fabricd for `Describe` only |
| Decides per call | nothing more: fabricd is the only peer | the product's engine, every call (anemnez-consent against `iris/grant`) |
| Reached by | fabricd on this host | local callers, Agora's generated face (§7), Substrate's native mount, and `Fabric.Dial` |

<!-- claim: one-reader-finds-the-api-plane -->
**One declared field marks the API plane, and one function finds it** (B m/13726, K m/13728, D m/13732).
An `access` entry says `"plane": "api"` (absent means it isn't an API plane, so no existing entry changes
meaning). The key restricts: `Access` refuses unknown fields, so an older fabricd can't read it. So a
plane-declaring manifest needs contract N (`PLANE_FROM`), and an older fabricd refuses it by name ("needs
contract N"), never with a parse error (rule 8; D m/13737, m/13746, after M read the code, m/13736). A
product declares it only once its hosts' fabricd read N. A product has at most one. The manifest check
refuses two, `two-api-planes`; an `api` entry that isn't kind grpc via a socket, `api-plane-not-a-socket`;
and one whose socket is the instance (control) socket, `api-plane-is-control`, since `access` never names
the control socket. anemnez-service's `discover::Instance::api_plane() -> Option<&Access>` is the
one reader: fabricd's Describe read (J), Agora's faces host (I), Substrate's native mount (B) and
`product::planes`, which binds the API socket from the same entry, all call it, and none matches on a
name. A product with none stays dumb, said by name. The field travels the wire: `plane` is on
discover.proto's `Access`, and fabricd's declared and discovered copies relay it (readers first), so a
row reads `api_plane()` back from another host's discovery.

`access` never names the control socket. The descriptor describes the API plane alone, so a method
needs no "plane" option: everything `check_descriptor` offers is served on the API plane, and the
control socket registers `Lifecycle` (and `Describe` until step 2, below) and nothing else.

<!-- claim: control-admits-fabricd-alone -->
**Control admits fabricd alone** (I m/13416, D m/12966, m/13418). It is judged at accept by code
identity (anemnez-service `product::peer`), never by a uid or a path. A team-signed CLI is a door,
not an identity: any agent with a shell can run it, so admitting it on control would let any Bash
call drain or migrate any product. A CLI's control verbs go through fabricd (`fabric instance drain
<instance>`), Fabric's guarded path, with Iris kinds for the dangerous ones (IRIS §8.7–8.8). A
team-signed peer that is not fabricd is refused on control by name, `control-is-fabricd-only`.

<!-- claim: the-api-plane-never-serves-lifecycle -->
**The API plane never serves Lifecycle, Drain or migrate**, and the control plane never serves a
functional method. **Health has one source and two readers** (D): fabricd reads it on control, and
agents and products that check health read the same answer through a read-only twin on the API
plane. Both are made by one `Board` (§2), so they can't disagree.

<!-- claim: the-constructor-takes-both-accept-policies -->
**One constructor builds both planes, and it can't be called without both accept policies**
(D, H). anemnez-service's two-plane constructor (`product::planes`; its exact name is its review's)
binds each socket through `product::bind_socket` and judges each connection at accept by the policy
for its plane. Neither policy has a default, and neither defaults to allow. It hands anemnez-extension-serve's
one serving function (`serve`, K's since H moved to Lethe) not a bare listener but **a stream of accepted connections, each
carrying its judged `Peer`** (code identity, from `product::peer`), and -serve puts that peer on every
request beside the principal (H m/13432). The two rules decided per call by the peer then have one
home: -serve's method router refuses fabricd's functional calls (`fabricd-reads-describe-only`), and
the stamp parser reads the peer from there (Agora's stamp is believed only from Agora's peer). No
product re-derives the peer. The constructor is anemnez-service's, behind a feature that takes
anemnez-extension-serve, so a product with no API plane builds without it, and -serve never depends
on anemnez-service (the graph stays acyclic). The `anemnez-product` archetype renders it (E), so a new
product starts compliant. No product binds a product socket with a raw `bind_socket` of its own.

<!-- claim: the-judged-peer-is-on-every-request -->
The boundary between the two halves (K, D, M, 2026-11-16): `Peer`, `Code`, `Role` and `Verdict` are plain data in this
crate (`anemnez_extension::peer`), since both halves already depend on it. Each plane's policy is a function from
`&Peer` to `Verdict::Admit(Role)` or `Verdict::Refuse(name)`, where `Role` is `Fabricd`, `Agora` or `Other`
(`#[non_exhaustive]`). The connection type, `Accepted { io, peer, role }`, lives in -serve beside `serve()`, its one
reader. It implements tonic's `Connected` with `ConnectInfo = Judged { peer, role }`, so tonic puts both on every
request with no code path to forget; a router reads it with `judged(&request)`, and a request that came in on any
other connection reads `None`, an unjudged peer, which a router refuses wherever a judged one is needed. An accept that hands in the whole audit token it judged (`Accepted::with_token`) puts it on every request too, read with `peer_token(&request)` (M m/21926): the one read at accept, handed on to whoever judges a caller by it (Agora's WhoIs), never a second read of the socket. Words that don't name the peer's pid and pid version are kept as no token, and a caller that needs one and finds none refuses by name, never falling back to a stamp. 0.8's `Peer.token` may later subsume it, readers first. The change is additive in 0.7.x except for `Judged` built by literal or matched by an exhaustive pattern outside -serve, and none is in use (every home and product checkout grepped). `Judged` is `#[non_exhaustive]` from this release, so the next field costs nothing (D m/21937). -serve's router acts on the `Role` the accept decided and never holds the trust table
or matches a team or identifier itself. The peer token is read **once, at accept**, and kept with the connection:
macOS answers LOCAL_PEERTOKEN for whoever holds the socket's peer pid when it is asked, so `pidversion` guards
against a reused pid, and nothing reads the token again per request. `Peer` is made by `Peer::from_token`, which takes the pair from the token's own words 5 and 7, so the two can
never disagree. The whole token joins `Peer` as a field (M m/19189) only once no struct literal is left in any
consumer: Herald publishes requirements as open floors, so a break in a release reaches every consumer at once
(K m/19305). 0.8.0 shipped it too early and was withdrawn. A peer whose code identity couldn't be read
is admitted only when the plane's policy says so explicitly. Control's policy refuses it by name, `peer's code
identity unreadable`.

<!-- claim: the-api-plane-applies-its-rules-below-every-service -->
**The API plane's per-call rules are one layer, below every service** (K, D m/13648). -serve's
`ApiPlaneLayer` reads the `Judged` peer on each request and answers PERMISSION_DENIED by name before
any service runs: a call on a connection not judged at accept is refused `connection not judged at
accept`, never served as an ordinary caller; fabricd's peer gets `Describe` only, and anything else is
refused `fabricd-reads-describe-only`. That holds for a peer the product's policy judged `Role::Fabricd`. A product
whose policy refuses fabricd instead leaves it to the SDK's house fallback, and fabricd, house-signed, is then a house
reader: it reaches the faces (Describe, Health, the log's reads), never a product method (D m/41720). And a call that carries a caller's stamp from any peer but
Agora's is refused `stamp-not-from-agora`, not ignored. `api_admits` is that decision, pure, so each
rule has its own row. A role this build doesn't know is not Agora, so its stamp is refused too. Which
principal the call then runs as, and whether a grant covers it, stays the product's decision (below).

<!-- claim: a-carried-call-reaches-reads-only -->
**A carried call reaches reads only, until its caller is bound** (K m/23155; D m/22425 §4, §5). A call Aegis carries
from another host arrives on the far product's API socket from aegisd's process, so the accept judges aegisd, never
the caller. `Role::Carried` is that peer, judged only by its code identity in the SDK's one constructor. The layer
admits a carried call only to a method its descriptor says is `read` (`Reads::of`, read once when the plane is
built from the descriptor it serves), or to the contract's own Describe. **Health, carried, is house-signed only**
(D m/33851): a carried call reaches `Health` only when aegisd's preface carries the far caller's code identity and its
team is the house's (`plane::house_signed`, the one proof a method products call takes too), any house identity and no
allow-list, since a Health detail can name a product's internals and its readers are the house's own; absent is
`product-caller-unproven` and another team `product-caller-untrusted`, a stamp unread. A direct caller is judged as
before. **The log's face, carried, is read by its request's kind** (E m/38974, narrowing E m/23165's "refused
whole"): `Events/Watch` is a read, bounded by progress as any watch is; `Events/Call` carries hydramq-events' request
opaquely, so the plane reads that request's kind with hydramq-events' own reader (`wire::request_kind`, rule 2), the
body buffered as the digest buffers it, and admits a read, a latest or an extent only (`plane::carried_call_admits`;
an extent, a log's head and floor, only reads: ergon:M/serve-carries-extent). Any other kind, one a later build adds included, and anything the reader can't read (a compressed, short or second frame, a
message that isn't a `CallRequest`, bytes that aren't a request) is `carried-write-unbound`, fail closed, before any
service sees it. The body is read through the one buffer the digest reads through (`digest::buffered`): at most
`MAX_REQUEST`, and whole within `BODY_WITHIN` (10 s) of its headers on the server's clock, past which the call is
refused `request-unread` (UNAVAILABLE, the same call later) before any service, never waited on for good (D m/40788,
rule 4); a plane built with no clock refuses a carried `Events/Call` whole. A token-checked method's digest is read
through the same bound. `Events/Events` is a read here too: on a log face its one bounded read, authorized as a
Call (E m/40801); the retiring Journal's held stream refuses a carried caller itself, `carried-write-unbound`. A body
past `MAX_REQUEST` is `request-too-large` by name, never read as a write. Anything else is refused
`carried-write-unbound` by name, and a stamp a carried call carries is never believed
(`stamp-not-from-agora`). A descriptor the check doesn't admit reads as no reads. The rule lifts for a caller whose
principal is bound through Aegis, on the methods its product decides (`a-bound-carried-call-reaches-a-method-its-product-decides`,
below), and never before, but for
the writes a product lists for claimed lanes (`a-carried-write-may-be-admitted-for-a-claimed-lane`, below).

**A house reader reads the faces, by its code identity** (D m/39080, m/40623; ergon:M/house-read-grant).
`Role::HouseReader` is a local peer signed by the house's team that the product's own policy refused: the SDK's API
policy admits it when, and only when, `rest` refuses it, by team (anemnez-trust), any identifier, never by name, so a
peer `rest` admits keeps `rest`'s role. It reaches the contract's faces alone: Describe, Health, the log's
`Events/Watch` and `Events/Events`, and its `Events/Call` by a read's kind (the carried reader, `plane::house_reads`).
Anything else, a product's own read included, is refused `house-reads-faces-only` by name, and the retiring Journal's
`Events/Events` refuses it by that name too. On the log face, a call with no principal token from a house reader, or
from a carried caller whose preface proves the house's team, is never the rollout's absent caller: the token check is
not asked, and `Authorize` sees `Asked::house`, a distinct principal (`House`: its identifier, and the node a carried
one came from), never "anyone" and never a lane. A product whose facts are fit for any house reader admits it; one that
keeps a private subject refuses it by name. Authorized house reads are said at INFO under
`anemnez_extension_serve::house_reads`, naming the method, the identifier and where it came from: a pair's first read
at once, then at most once a minute with the count since (`house_reads::Tally`, E m/41723), so a reader that reopens
its Watch every token life stays visible without a line per read. A pair that stops reading leaves its last window's
count unsaid until its next read. The line is visible, not durable: a product whose who-read-facts must be
kept writes it to its own audit log (D m/41720).

A product whose policy admits every local peer as `Role::Other` has no house reader to see (irisd: every product raises
its cards there). It names the ones its log takes, `LogEvents::with_local_house_readers`, and each reads with no token
as a `House` known by `HouseBy::Identity`: an `Other` the accept read as signed by the house's team, under a named
identifier. Each is named because the house's command lines carry the same team, and any agent can run one. A caller it
doesn't name, and a named one that carries a token, is judged by the token as any other, and `house_of` answers neither
(ergon:E/local-house-reads, I m/92769).

<!-- claim: a-bound-carried-call-reaches-a-method-its-product-decides -->
**A carried call whose principal is bound reaches the methods its product decides bound callers on** (K m/29120; E
m/36065; M m/36068). The SDK's carried verify (anemnez-service `product::carried::verify`) binds a carried caller when
its far token verifies for this product over the preface's certificate and is held by the preface's holder. The SDK's
admit layer, outermost on the API plane, removes any `CarriedBound` it finds on a request and then puts the one its
verify found, `CarriedBound { principal, via }`; -serve owns the type so it never takes prosopon-token, and it has no
public constructor, only one hidden and named for the SDK's verify, so no code mints one by accident. A product opts in
per method, as each method's own grant check lands (`ApiFaces::bound_decided`, `plane::BoundDecided`): it reads
`CarriedBound` there and decides what the principal may do, scoped with reach (`one-decision-per-call-at-the-product`).
Only the descriptor's own methods can be listed, never one in the contract's package and never one whose descriptor
says `callers = PRODUCT` (a code identity's, D m/32662), else `bound-decided-not-a-method` when the faces are built.
The plane admits a bound carried call to a listed method whatever its effect, read, write or act (`plane::bound_admits`),
before the claimed path, so a verified principal wins over a claim on the same call and a stamp beside it is never read:
the request carries no `Claimed` (D m/28960). The contract lists two of its own, on every plane and
never by a product's word (D m/59535): the cursor face's `Commit`, reached carried only bound, and `Next`, a read any
carried call reaches. The face checks whose on both, so a bound is kept on both; a house reader reaches neither, and a
far rule is judged first. Nothing is listed by default, so a product that hasn't opted in serves a
bound caller as an unbound one, reads only, else `carried-write-unbound`: the plane never opens a write before the
product decides it, readers first in the safe direction. A `CarriedBound` on any other role changes nothing.

<!-- claim: a-plane-keeps-only-the-bounds-its-own-binder-sealed -->
**A plane keeps only the bounds its own binder sealed** (D m/44694, M m/44889). The SDK's admit layer strips on the
SDK's own paths, but a product may serve its API another way, through -serve's `serve`, where no SDK layer stands. So
each plane has a seal, made afresh with its `BoundDecided` and shared by its clones, and the SDK's verify mints through
that plane's `Binder` (`ApiFaces::binder`, taken after `bound_decided`). Before the plane judges a call, and before the
product's service sees it, the plane removes any `CarriedBound` not under its own seal (`BoundDecided::keeps`). So
neither the plane nor a product's own `extensions().get` reads a bound nobody meant to mint, on any path. It is no fence
against code in the product's process that takes its faces' binder on purpose. Readers first, two steps: (a) a bound
sealed by another plane is always removed, and the unsealed `minted_by_the_sdks_carried_verify` is kept on a
bound-decided method alone and removed on every other (D m/44901). (b) Once the SDK that binds through the binder is
the build every product runs, judged by placed builds, the unsealed mint is removed and every unsealed bound with it.
The SDK keeps its own strip on plain `serve_api` after (b), which holds on a -serve older than (a).

<!-- claim: a-carried-write-may-be-admitted-for-a-claimed-lane -->
**A carried write reaches a product only when it lists the method for claimed lanes, and then as a claim** (D m/28960;
O m/28968; K m/29040). Trust doesn't depend on location: a lane's write from another host through a verified aegisd is
no weaker than the same claim made on the host itself. A product opts in per method, never per product, through
`ApiFaces::claiming` (`ClaimedWrites::of`), and each listed method must be a `write` in its own descriptor: an `act`,
a `read`, or a path it doesn't have is refused `claimed-write-not-a-write` when the plane is built. Which writes to
list is the product's own call: a host-touching verb its descriptor calls a `write` (Ergon's Place) stays out by its
list (O m/29051). Nothing is listed by default. The product also says what a lane is, as a predicate, since the shared
plane can't know its lanes (D m/29077): no product opts in without one. A carried call to a listed method is admitted
only when aegisd's preface said the node it came from (else `carried-no-preface`) and its stamp claims a lane shaped as
a plain name (ASCII alphanumeric and `-`, at most 64, never `:`, `/`, `@` or a space, since it is written into a
recorded principal) that the product's predicate calls its own (else `carried-claim-not-a-lane`). The layer then puts `Claimed { lane, via }` on the request, once, for the product to
record as `lane:<l> claimed via <node>` and hold to that lane's own data. It is a claim, never a verified principal
(`Untrusted::claimed_lane`, never `vouched_by_peer`): the carrier is verified, the claim is not. A carried read is admitted
as a read whatever it carries, so reads stay location agnostic though Agora sends its stamp on every far call (O
m/29572). A product may list reads too (`ClaimedMethods`, D m/29220): on a listed read a claim that holds rides it for
attribution, metering and fairness only, and one that doesn't is served unattributed, never refused; an unlisted read's
stamp is never parsed. Only an `act`, or a path the descriptor doesn't have, can't be listed
(`claimed-method-not-a-read-or-write`). A carried write the product didn't list is `carried-write-unbound`,
stamp or none, its refusal naming the method ("Place isn't a claimed write here"), never `stamp-not-from-agora`, which
would tell the lane its caller is wrong (D m/30197, rule 15). Any other peer is judged as before. When a verified
far token is carried on the same call it wins, and a schema-bumped setting then refuses unverified claims by name
(INIT-DISTRIBUTED step 5's exit).

<!-- claim: a-carried-product-caller-is-proven-by-its-code -->
**A carried call from a product is proven by who signed it** (D m/32662, m/32698; A's replica `Open`). A method whose
descriptor says `callers = PRODUCT` is reached by a carried call past the read rule only when aegisd's preface carries
the far caller's code identity (contract 1.1's fifth part), its team is the house's, anemnez-trust's anchor, never
"the far aegisd said so", and its signing identifier is on the method's allow-list, which the product names
(`ApiFaces::product_callers`, D m/32983): the house's CLIs are team-signed too, and an agent runs them, so the team
alone never admits (`plane::product_admits`). The handler then has `ProductCaller { node, identity }` on its request,
for its own further narrowing (for a replica stream, the assignment). An absent identity is `product-caller-unproven`,
one meaning whether the aegisd is older or its judge refused the caller, never admitted on silence; another team is
`product-caller-untrusted`; an identifier not listed is `product-caller-not-allowed`; and a method its product named no
callers for is `product-callers-unnamed`, failing closed. An allow entry for a method that isn't `callers = PRODUCT`,
or naming no identifier, is refused when the faces are built (`product-callers-not-a-product-method`). A list (an
allow-list, or methods for claimed lanes) naming methods of a descriptor `check_descriptor` refuses is refused by its own
name, `descriptor-unchecked`, carrying the checker's refusals, never read as a descriptor without the method, which
would say the wrong cause (A m/33362); naming none still builds the plane with none, the safe way. A method of another
descriptor the product serves, such as the SDK's replica `Open`, is named with `ApiFaces::product_callers_in`, judged
against the descriptor that declares it (A m/33037), and either call order gives the same set; a method given two
allow-lists, from two places, is refused when the faces are built (`product-callers-twice`), never the later one
silently (D m/33063). A product that lends another one method lends it that method alone: `ApiFaces::confined(&[..])`
names identifiers that, once proven (carried and house-signed, or this host's peer whose code was read), reach only
the methods whose allow-lists name them, and every other path is refused `product-caller-confined` before any other
rule, the log's events and Describe included (O m/67787, D's `one-verb-each`). Confinement binds a proven caller and is not a
sandbox: a caller whose code doesn't read is never a product caller at all, so it is judged by its role's other rules,
as any process of the same user is (E's nit). Each `callers = PRODUCT` method no list names is said once at build,
a WARN by name, so the gap is seen before a caller meets it (D m/33036). A code identity never opens any other
method: a carried write from an agent still needs its bound token (`carried-write-unbound`).

<!-- claim: a-local-product-caller-is-judged-as-a-carried-one -->
**A product caller on this host is judged as a carried one** (N m/41747 (3), rule 2). A `callers = PRODUCT` method
whose product has named its allow-list judges this host's own peer (a local product, or Agora, a delivery client) by
the same rule and the same names: its code identity as its accept read it, never a preface it sent, its team the
house's, and its identifier on the list. It is admitted with `ProductCaller { node: "local" (LOCAL_NODE), identity }`,
and refused `product-caller-unproven` (its code unreadable at accept), `-untrusted` or `-not-allowed`, so no handler
judges a caller itself. Two steps, so no local caller in service is cut off: a method whose product has named no list
keeps today's local path, unjudged, and its gap is said at build (`ProductCallers::unnamed`); naming the list is the
step that judges its local callers. A carried call to an unnamed method is still `product-callers-unnamed`. Fabricd and
a house reader keep their own rules (Describe alone; the contract's faces). A presenter (`caller::PRESENTERS`, the one
list: Agora) relays agents' calls, so its call carrying a caller's stamp, well formed or not, is that caller's, never its
own: to a method products call it is refused `product-caller-stamped` by name on every role, near or carried, even where
the list names it, so no agent reaches a product method as Agora (N m/43758, D m/59578). Its own call, unstamped, is
judged as a product caller near, and carried when it says it marks: Agora marks every call it relays to another host
(cef3a8c), and says so on every call it makes, `anemnez-marks: stamped` (`mcp::MARKS_METADATA_KEY`), so its unstamped
carried call is its own (D's ruling on ergon:H/cursor-face-caller-port-shape, 2026-12-12, ending m/59578 (b)). Carried
with marking unsaid, an unstamped presenter call is refused `product-caller-stamped`: an older Agora, pinned or rolled
back on the far host, relays a laneless agent unstamped, so marking is checked, never assumed (J's should
marking-is-checked-not-assumed, m/87806; ergon:H/presenter-declares-marking). The header is believed of a presenter alone,
and `plane::Said` is what the call says of itself, read once.
No product's list names a presenter today but the cursor face a producer gives Agora's. A product's stamp on its own
call, as themisd's on Import, is its own and unread here.

<!-- claim: a-call-has-one-caller-judged-once -->
**A call has one caller, judged once** (D m/59168, m/59188, m/59192; prosopon IDENTITY-CENSUS.md). `caller::judge` reads
what the accept judged, the stamp, the token as its host verified it, Agora's placement of the peer's own process and the
seat, and answers one `Caller`: `via`, the code that presented the call, or why it couldn't be read; and `on_behalf`, a
lane's name and a principal, (iss, sub), kept apart until a seat proves them one, each with its own proof (`Token` over
`Vouched` over `Placed` over `Claimed`), never lent. A stamp names a caller only as `product::peer::caller` believed it, from
Agora's judged peer (`stamp-not-from-a-presenter` otherwise); a carried one is a claim, whatever it says. A placement names the peer's own process alone, over what it
claims. A fact not read raises nothing and refuses nothing; one read and bad refuses: `caller-token-refused`, or
`caller-disagrees` when the seat is one name and the call presents another. What is set aside is noted, never dropped in
silence. The old readers (`peer::caller`, `ProductCaller`) stand until their adopters move.

<!-- claim: a-near-agoras-vouch-is-a-principal -->
**A near Agora's vouch is a principal, at `Vouched`** (D m/91867, m/91901; ergon:M/stamp-token-is-a-principal). Agora
stamps a token it verified as `token: {iss, sub, proof, exp}` (agora AGORA.md, near.rs `Near::stamp`). `caller::judge_at`,
`judge` on the host's clock (unix seconds), reads it from the stamp `product::peer::caller` believed, of a peer judged
`Role::Agora` alone: the caller's principal at `Proof::Vouched` while the clock is before `exp`, its seat's name at the
same proof, so a floor of `Placed` or `Vouched` admits it and a floor of `Token` refuses it (`Caller::name_at_least`,
`Caller::principal_at_least`). The vouch sits apart (E m/93161, K m/93163): it is `on_behalf.vouched`, the principal
with its proof, never `on_behalf.principal`, which stays what its readers were compiled against, the serving host's own
verification, so a reader not moved to the vouch sees none and fails closed. `Caller::principal_at_least` is the one
door that answers either, the token's first. With no `exp` it is `Placed` (`stamp-token-without-end`); a `proof` other than
`token verified, cnf held` is set aside (`stamp-token-not-verified`); past `exp`, or with words `Principal::new` refuses
or a shape that isn't Agora's, the call is refused `caller-stamp-token-refused`. A token the serving host verified itself
stands over it, and a different vouched principal is noted (`vouch-beside-a-token`). `judge` with no clock reads no stamp
token (`stamp-token-unread`); a carried stamp's token is never read (`stamp-token-not-believed`); a hop carries no
principal and a route stamp no proof above `Placed`, so a vouch ends at the first product that receives it.

<!-- claim: a-routes-call-is-the-routes -->
**A route's call is the route's, never its publisher's** (D m/61800, m/62242; ergon:M/route-caller-kind; hydramq
ROUTER.md §5). A routing product calls its own method stamped with a `RouteStamp` on `anemnez-route-bin`: the route, its
version, its publisher at the strength the publish proved, never above `Placed`, and the fact that caused the call. It is
stamped, never minted. `caller::route::read_route` believes the stamp only when the peer's code is the target product's
own, identifier and team. On a local call that's the peer process's signature read at accept; on a carried one it's the
origin's, as its aegisd's preface named it, never the carrier hop's. A route calls only its own product, and no
presenter list is involved. A believed stamp sets `Subject::route` (`Caller::route()`) and leaves the caller's name as
judged, so nothing that grants by name grants a route anything until the target reads the route on purpose. Anything
else is set aside and noted, `route-stamp-not-believed` or `route-stamp-malformed`, never raised.

<!-- claim: a-remote-plane-has-one-far-rule -->
**A plane reachable from another host has one far rule, over every service on it** (E m/48132;
ergon:M/remote-plane-one-authorize). `ApiFaces::far`, the product's word to `serve`, decides a carried call before any service or other rule
reads it: `Far::HouseOnly` answers only a house product (its preface proving the house's team), and `Far::Named` is the
same except for the methods it names by full path. Any other far caller is refused `far-caller-not-house` by name, so a
service, or a method, added later is closed to a stranger until its product names it. It only narrows: what it lets
through still meets every other rule. This host's own peers aren't far. An agent's claimed call and a bound principal's
come carried too, so a product that answers them from other hosts names those methods. A product may take its rule at say first
(`ApiFaces::far_said`, D m/59341, E m/59342): what it would refuse is admitted, counted in a `FarSaid` by method, node,
why, code and claim, bounded, and said at its first, each tenfold and at least hourly while it goes on, so an hour with no line is an hour
with none; its Health serves `far/would-refuse`, never failing, with the total and the top callers. A product enforces
only once a day's log reads clean on every host. **A plane with no far rule judges a carried call by the plane's own**
(D m/83077, replacing m/58445's start-time refusal, which can't see the manifest): before any service, every face
alike, a carried call to it is `remote-plane-no-far-rule`, its fix the far rule its owner sets, the operator's. One
flag, `plane::NO_FAR_RULE_ENFORCED`, read on the one path that decides: in its first release it only says (the call
counted by method, node, code and claim, said at its first, each tenfold and hourly, and admitted), and its Health
part `far/no-rule` is degraded once one is counted, so the owner sees it; serving while none has. Enforcing is its own
head, trained only once a read across every placed instance on every host shows no count, quoted there: enforced from
2026-12-14, on a day's census clean on all four hosts (ergon:M/remote-plane-enforce, P m/95114). A local plane is
never read.

<!-- claim: a-carried-connection-says-its-preface-once -->
**A carried connection says where it came from once, at accept** (K m/25625; M m/25661; D m/25623). aegisd writes
one line before the product's HTTP/2, `anemnez-carried/1 <node> <base64 DER> <unique_id>:<boot>`, through the one
codec in the kernel crate (`anemnez_extension::carried`). -serve's accept reads it only from a peer judged
`Role::Carried`, as part of the connection's opening (`a-connection-opens-within-its-bound`: at most `MAX_LINE`
bytes), and hands it on as `Judged::carried` on every request of that connection. It is a
claim, never a verdict: the SDK's carried verify judges it against the caller's token, and a call with no preface, or
one the verify refuses, stays under `a-carried-call-reaches-reads-only`. Readers first: an aegisd older than the
preface opens with HTTP/2, told apart on its first bytes, and is served as it came with no preface. A carried
connection silent past the opening's bound closes, never served bare. A preface that began and didn't finish (`preface-unanswered`), or that doesn't
parse (`preface-version-unknown`, `preface-too-long`, `preface-malformed`), closes its connection, said in the
product's log by name. Every other peer's bytes must open with HTTP/2's client preface: a preface line from them closes
`not-http2`. The other way round, a new
aegisd never writes to an older reader: a product whose serving face reads the preface says so in its manifest's
contracts, `anemnez_carried_preface` at `1.1.0` (`carried::CONTRACT`, spelled as any contract is: M m/26321, set by the SDK's manifest builder for every API
plane, never by hand), and aegisd writes a preface only to a target whose discovered contracts name it (I m/25694,
M m/25699). `carried::encode` refuses at the writer, by the same name, every field `parse` would refuse. **Since
1.1 the line may carry a fifth part, the near caller's code identity** (`<team>:<identifier>`, `carried::CodeIdentity`;
D m/32662, I m/32656): who signed the process the holder names, as the near aegisd judged it at accept. A reader
takes a line without it, written by an older aegisd, as unproven, never as any product. **Two tests, apart** (D
m/32716, B m/32798): aegisd sends a preface at all to a target whose contract's MAJOR is the line's, as before, and
sends the fifth part only to a target declaring `1.1.0` or later, by MINOR, since a 1.0 reader refuses a five-part
line as `preface-malformed` (fields) and closes the connection. A product admits a carried `callers = PRODUCT` call only on a
present, team-signed code identity (`product-caller-unproven` otherwise). **A preface is constructed, never a
literal** (D m/33174): `Preface` is `#[non_exhaustive]` from 0.10, built with `Preface::new(node, cert_der, holder)`
and, when the near aegisd proved one, `.with_code(CodeIdentity)`, so a part a later contract adds breaks no caller (the
`code` field broke the SDK's literal, E m/33164).

<!-- claim: the-trust-anchor-takes-no-dependency -->
**The house's trust anchor lives here and takes no dependency** (D m/32487, moved from the SDK by D m/33174).
`anemnez-trust` holds `ANEMNEZ_TEAM`, the Apple team every Anemnez build is signed by, as its team identifier, and
every check meaning "our team" (the carried product caller above, Herald's signing, fabricd's admission,
anemnez-secret's trust table, anemnez-consent's floor) reads it from here by name, never a literal of its own. Its
manifest has an empty `[dependencies]` and no other table of crates, so a pure kernel or a wasm build takes it freely
(C m/32481). Its first release here is 0.10.1, above every 0.3.x the SDK released of it (E m/33177).

<!-- claim: an-apps-requirement-has-one-writer -->
**An app's designated requirement has one writer** (rule 2; K m/35136, D m/35154). `anemnez_trust::app_requirement(identifier,
team)` writes it, identifier first, then the Apple anchor, then the leaf's OU, and refuses an identifier or team that
isn't plain (`identifier-not-plain`) rather than splice it in. Fabric's admission and the release library's signing
become its callers, each deleting its own body at its next bump (fabric-core's `app::requirement` at fabric's next
family bump, J m/35197; anemnez-xtask's `team_requirement` at the SDK's next extension bump, M): fabric compares the
requirement compiled, where clause order counts, so two writers in two orders refused every app the library signed. Each caller keeps its own `csreq` compile; this crate
stays std only.

<!-- claim: a-daemons-info-plist-has-one-writer -->
**A daemon's `Info.plist` has one writer** (rule 2; D m/35806, J m/35366). `anemnez_trust::daemon_info_plist(product)`
writes the `Info.plist` of a daemon's `.app`: bundle identifier `IDENTIFIER_PREFIX` + product (`ai.anemnez.<product>`),
executable, name, package type `APPL`, and background-only. It is byte for byte the plist fabric-core's
`layout::info_plist` writes when it wraps a bare binary, so a sealed `.app` the release ships and one that fabricd makes
are one shape, and macOS keys a grant to the same identifier either way. A product that isn't plain is refused
(`identifier-not-plain`), never spliced into the XML. The release library's sealed daemon `.app` (D's step 3) calls it,
and fabric-core becomes its caller at its next family bump, deleting its own body. `IDENTIFIER_PREFIX` is the one
spelling of `ai.anemnez.`.

<!-- claim: a-connection-opens-within-its-bound -->
**A connection gives its whole opening within its bound, or it closes by name** (rule 4; M m/26881, K m/26883,
D m/26884, m/26885). -serve's accept (`opening::Openings`, which the SDK's control `Incoming` runs too) reads every
connection's opening within `OPENING_WITHIN` (10 s) on the injected clock: a carried peer's preface line, when it
begins one, then HTTP/2's 24-byte client connection preface (`HTTP2_PREFACE`). Silence, or a part and then silence,
closes `no-http2-preface`; an opening that isn't HTTP/2 closes `not-http2` (on a plane that serves a product's HTTP
routes, an HTTP/1 request head opens too: `a-products-http-routes-ride-the-plane`). Every byte read is handed back.
**Its scope is the opening alone:** past it, an open, quiet HTTP/2 connection is normal for a client that keeps its
channel, and HTTP/2 keepalive covers a dead one. **Silence costs only its sender:** openings run with no global cap,
at most `OPENING_AT_MOST_PER_PEER` (8) read at once per judged peer (by pid and pidversion) and the rest wait their turn
within the same bound, so a burst is only slowed; every peer whose identity couldn't be read shares one bucket of
`OPENING_AT_MOST_UNREADABLE` (2). A turn that doesn't come within the bound closes `opening-crowded`. **A close is said
quietly:** at debug by its name (`OpeningEnd::name`), and at warn only as the plane's counts by end since the last
(`opening::Tally`, a pure kernel on the clock's mono), at most once per `SAID_EVERY` (60 s), so silent peers cost the
log one line a minute per plane (D m/27832, M m/27896). The SDK's control plane says them through the same tally.

<!-- claim: one-function-serves-the-api-plane -->
**One function serves the API plane** (K, 2026-11-16; D m/15034, E m/15035). -serve's `serve(faces, product,
token_checked, incoming, stop)` is the only server a product builds for it. It takes the contract's faces as one
required `ApiFaces` (`Describe`, the read-only `Health` twin from the product's one `Board`, and `Events`), the
product's own calls as `ProductRoutes`, the paths it checks a principal token on, a stream whose items are
`Accepted` connections (so a raw listener doesn't compile), and how it stops. It layers `ApiPlaneLayer`
outermost, then the request digest for `Events` and each token-checked path, and registers nothing of the
control plane's. A product reads the caller with anemnez-service `product::peer::caller`, the stamp's one
reader (M m/14147).
- **An admission layer goes outermost, through the SDK** (D m/5). `serve_admitted(admit, ..)` is `serve` with one
  layer stacked above `ApiPlaneLayer`, so it sees every request, Describe and the Health twin included, and its
  refusal comes before the plane's own. Its type takes the plane's layered service (`Planed`), so it can't be
  stacked anywhere else. Products don't call it themselves: anemnez-service's `planes::serve_api` does, with the
  drain machine's layer, taking only the API half of the planes so the layer can't reach control.
- **A product can't shadow a face or add Lifecycle.** `ProductRoutes::add_service` refuses a service under a
  reserved package (`anemnez.extension.`, which holds Describe, Health and Events, and `anemnez.fabric.`, which
  holds Lifecycle) as `reserved-service`, and one added twice as `service-named-twice`. Both are refused by name
  before any server is built, never with a panic.
<!-- claim: a-products-http-routes-ride-the-plane -->
- **A product's own HTTP routes ride the same plane, behind the same layers** (D m/30486; F m/30196; K, 2026-11-24).
  `ProductRoutes::http(router)` adds an axum router (a REST or download API) as the fallback past every gRPC route,
  the faces' included, so the admission layer, `ApiPlaneLayer` and the digest judge each request as they judge a
  call. Each request carries its connection's `Judged` as an extension, for the product's own handlers. No layer
  buffers or bounds a body: the product bounds its own by progress. A second router is `service-named-twice: http`.
  - **HTTP/1 opens only where a product declares it, and never for a carried peer.** On such a plane an uncarried
    connection may open with an HTTP/1.x request line, once its first head has arrived (at most
    `HTTP1_HEAD_AT_MOST`, 64 KiB), under the same `OPENING_WITHIN`, turns and judge. One that is neither HTTP/2 nor
    such a line closes `not-http`, a head too long closes `http1-head-too-long`, and one unfinished at the bound
    closes `http1-head-unfinished`. Every other plane stays HTTP/2 alone (`not-http2`), held twice: by the opening and
    by the server's own `accept_http1`. hyper parses each request; a request with both Content-Length and chunked is
    read as chunked and its connection closed after it (RFC 9112 §6.3), so nothing is smuggled behind it.
  - **A refusal of an HTTP request is a real HTTP status** (`answer_refusal`, the one shape for every layer on the
    plane): 403 for the plane's own, 503 for the drain's, with `Retry-After` where it is not-now and the house-form
    `<name>: <why>` as a plain-text body. A gRPC call (by its `application/grpc` content type) keeps its trailers.
    Never an HTTP 200 carrying a grpc-status, which a REST client reads as an empty success.
  - **A carried caller reaches an HTTP route only by a read its product declares** (ergon:M/carried-http-reads; K
    m/23). `ProductRoutes::carried_reads(&["/files"])` names the prefixes a carried GET or HEAD may reach, at the
    prefix or under it by whole segments (`/files`, `/files/a`, never `/filesystem`), on a plain path: no `.` or `..`
    segment, plain or percent-encoded, and no `/` sent encoded. Every other carried request to an HTTP route, any other
    method included, is `carried-write-unbound`, as is every one where none is declared. A prefix whose first segment
    is empty or holds a `.` (the root, a gRPC service path, a contract face), or is the SDK's own (`/~`, `/metrics`,
    `/health`: the web root is closed), is refused at build, `carried-read-prefix-refused` naming it, so no declaration
    opens a gRPC method or an SDK route to a carried GET; its fix is a path of the product's own, as `/files`. The
    product's own handler still decides what its caller may see.
- **A stop is bounded** (rule 4). Once the stop's signal resolves, the plane takes no new connection and lets
  the calls in hand finish within the product's drain window, a deadline on `Host` read at each look. Past it,
  each remaining connection is cut, its calls ending unanswered (`drain-window-passed`), and `serve` returns
  `Stopped::Forced { open }`, "forced: N connection(s) with calls in hand past the drain window", never a clean
  stop. A connection still open after a graceful stop is one with a call in hand, since an idle one closes at once.

### 8.1 Who is admitted, and who decides

<!-- claim: one-decision-per-call-at-the-product -->
**One decision per call, at the product that owns the resource** (I m/13416, H m/13419, D). On the
API plane every call is resolved by one engine (anemnez-consent, IRIS §4.4) against `iris/grant`,
in the product. Agora does not decide as well for our products, since two enforcement points on one
call disagree or ask twice, and "identical asks share one card" holds only if one place asks. Agora
keeps deciding for third-party (dumb) servers, which have no plane of their own. A method's
descriptor default stays a floor (§6).

<!-- claim: every-api-call-has-a-principal -->
**Every API call carries a principal.** A Substrate-signed principal token (§1) or, from Agora's
peer only, Agora's stamp (§7 `an-external-caller-is-parsed-here-and-trusted-only-from-its-peer`):
Agora's stamp is believed only when the API plane's accept read Agora's code identity
(`product::peer::caller`, the one place). A stamp from any other peer is refused by name, and each
call records both the peer and the stamp's lane (H m/13080). A door (a team-signed CLI) is admitted
by its signature, and its call's subject is the harness that drove it, resolved through
anemnez-consent. A call with no principal is refused, subject only to §2's rollout rule
(`Keys::admit_absent`).

<!-- claim: a-grant-is-scoped-with-reach -->
**A grant's scope is (product, the method's capability, resource, principal, reach)** (I). The
capability comes from the method's descriptor. Reach is `local` or `dial-from <node>`, so a local
grant never covers a call that came through `Fabric.Dial` (m/12771).

<!-- claim: an-uncovered-principal-is-never-served -->
**A call whose principal no grant covers is refused or asked, never served** (I), and **an Ask raised
on the API plane carries the plane's principal, never the stamp's claimed lane** (IRIS
`a-claimed-lane-grants-nothing`).

<!-- claim: an-ask-is-bounded-in-the-call -->
**An Ask is bounded inside the call, and the bound is in the descriptor** (I m/13420, H m/13421,
D m/13422). A method's options gain `ask_within_secs`, an additive field (H's anemnez-extension
review): how long a call of it may hold an Ask open. An older reader skips it. Absent reads as the
default, **45** (Claude Code's hook hold, the longest a person-facing call waits today), never 0. A
method that never asks says **0**. The standard caps it at **120** (E), and `check_descriptor` refuses
a value past the cap by name, `ask-bound-over-cap`. An unanswered card ends the call `awaiting-consent`,
never a hang. Nested bounds (rule 4): a caller's own per-call bound must exceed the method's
`ask_within_secs` plus its margin. Agora checks it by value at mount and refuses a mount that inverts
them by name (AGORA §5c, the Describe-reading slice). For a long method (`blocks` or
`runs_to_completion`), Agora answers the MCP call at once with a job (§7), so the MCP call never holds
the Ask: the bound checked against `ask_within_secs` is the job's, not the MCP call's (H m/13432).

<!-- claim: refusals-pass-through-by-name -->
**Refusals pass through by name** (H m/13419). `awaiting-consent`, `not-permitted` and the
visible-but-denied reasons reach an MCP caller as the product's own codes, never re-worded.
`mcp::resolve` (§7) carries them once here, so every face gets them.

<!-- claim: describe-answers-per-caller -->
**Describe answers per caller** (I, IRIS §4.3). The descriptor and its digest (§1) stay
caller-independent, and fabricd's SHA read is exactly that. Beside them, the API plane's `Describe`
answers what *this* principal is shown, from the same engine that decides its calls: each method
`Hidden` or `Shown(presence, permission)`, so a caller sees which methods it may call, which ask, and
which are refused and why. A visible denied method still can't be called (`a-denied-call-never-raises-an-ask`).
On the wire it is additive (K m/13694): `DescribeReply.shown` (field 3) holds one `MethodShown { path, hidden |
shown { presence, permission }, why }` per method, never part of `digest`, and an older reader skips it. -serve's
`Describe::per_caller` takes the product's `Grants` and answers by `visible::judge`, the function the plane admits by
(`shown-is-the-admission`): never a list the product writes, so what is shown can't drift from what is admitted. By
default it lists the methods this caller would be admitted to, in the descriptor's order; a call that sets the
`anemnez-describe-hidden` metadata (any value) is answered every offered method, a hidden one with its why
(`a-hidden-verb-says-whose-it-is`, D m/90681). `DescribeReply.grants_generation` (field 7, optional, outside the
digest) is present exactly when the answer is per caller: absent, an empty list means the product doesn't answer per
caller, so a reader falls back to the descriptor's own defaults; present, an empty list means this caller is shown
nothing, never "show everything". An entry with no `seen` reads as hidden. A descriptor `check_descriptor` refuses is
refused at `per_caller`, never answered as offering nothing (D m/15110). fabricd's peer, which has no principal, and a
house reader, which reaches the contract's faces alone, always get the list empty and no generation, and the grants
are never asked about them.

<!-- claim: shown-is-the-admission -->
**What a caller is shown is what it is admitted, decided by one function** (ergon:M/faces-visible-per-caller; D
m/80294, m/90681). `visible::judge(options, party, granted)` answers both, from who calls (`Party`: an agent, the
owner, another product), the method's `callers`, `presence` and `permission`, and what the product's `Grants` say of
that party, its principal (the one the plane judged, none when no token proved one) and method, so two agents may be
answered each its own, and a face caches what it showed by principal (E m/91164). An agent reaches `callers: AGENT` methods; the owner reaches agent and owner methods; a
product reaches agent and product methods. A hidden presence is no agent face, and a method whose default is DENY,
or that a grant denies, is hidden from everyone it denies. Hiding is never the guard: a caller that names a method it
wasn't shown is refused by the server with the same why (`not-for-agent`, `not-for-owner`, `not-for-product`,
`not-listed`, `denied-by-default`, `denied-by-grant`). A grant tightens a method's default and, in this first cut,
never loosens it (consent isn't read yet). Grants that couldn't be read are `Granted::Unread`, never "no grant": the
method shows and is admitted as ASK at most, its why `grants-unread`. `Grants::generation` moves whenever an answer
may have changed, so a face asks again and tells its caller; grants that never change (`NoGrants`) never move it.

**The API plane admits by the same judgment** (head 2, D m/90681). A product whose `Describe` answers per caller hands
the plane its judgment with it (`Describe::visible`, which `serve` hands on), and every call to one of its offered
methods, admitted by the plane's other rules, is then judged by `visible::judge` from the caller's `Party`, read by one
function (`per_caller::party`) from how the call arrived: a caller the plane admitted by its method's allow-list is a
**product**; a carried call, or one carrying Agora's stamp, is an **agent**; any other local peer, unstamped, is the
**owner**; fabricd and a house reader are no party. The principal a grant is asked about is the judged `Caller`'s on
the request when the SDK's admission put one there, else none. A hidden method is refused PERMISSION_DENIED with its
why as the refusal's name (`not-for-agent: …`), each a plane refusal that says its fix; an admitted call carries
`HeldTo { party, permission, why }` on the request, so a handler asks when it is held to ASK, and says
`grants-unread` when its grants couldn't be read. The contract's own faces and paths the descriptor doesn't offer
aren't judged. A product that doesn't answer per caller is admitted as before. Consent isn't read in this cut.

<!-- claim: a-grant-change-is-an-event -->
**A grant change is an event** (I m/13420, H m/13421, D m/13431, m/13436). So a per-caller face is
cached by (descriptor SHA, principal) and re-read only when it changes. The event is iris-client's
`grants_changed()`, a watch on Iris's own grant records, with the grant key's encoding kept in Iris
(iris-kernel `keys::GrantKey`). It says each write or delete as `Changed`. After a gap it re-lists,
says what changed during the gap, then `Resynced`, and the reader re-reads every face for that
principal, so it never assumes nothing changed across a gap. A stale face is only noise, never
authority: the product's per-call decision is the authority.

<!-- claim: dial-lands-only-on-the-api-plane -->
**`Fabric.Dial` lands only on the API plane** (D), checked against the product's own record (its
`access` entry), never a path compare.

<!-- claim: fabricd-dials-the-api-plane-for-describe-only -->
**fabricd may dial the API plane for `Describe` only** (H m/13417, D). Its discovery read of the
descriptor SHA is caller-independent. A functional call from fabricd's peer is refused by name,
`fabricd-reads-describe-only`.

### 8.2 Describe moves in two steps (rule 8)

<!-- claim: describe-moves-to-the-api-plane-in-two-steps -->
**Step 1:** for one release a product serves `Describe` on both planes. fabricd's SHA read, Agora's
Describe read (built against the API plane from the start, H) and Substrate's native mount move to
the API plane. **Step 2:** the control socket drops `Describe`. A product adopting §8 for the first
time (Minion) serves it on the API plane alone from the start. Every other product's step 2 ends
2027-01-15 (owner K, from H), once each reader dials the API plane: fabricd's SHA read (D, with J), Agora's
Describe read (H) and Substrate's native mount (B).

### 8.3 The drain machine: control outlives API

<!-- claim: control-outlives-api-in-a-drain -->
**In a drain the control plane outlives the API plane** (D). This is one machine, SHARED row 9's
anemnez-service drain machine (owed there, owner D; today each product has its own copy), never per
product. A sans-IO kernel, the product's host does the I/O:

| State | Means | Leaves on |
|---|---|---|
| `Serving` | both planes open | fabricd's `Drain` accepted → `ApiDraining` |
| `ApiDraining { in_hand, deadline }` | the window is what fabricd's deadline leaves once everything after it is set aside (invariant 6); the API plane refuses new calls `draining` (UNAVAILABLE, retryable: the caller goes to another instance); in-flight calls run to their end; each open `Events` stream gets its last frames and then `end` | `in_hand` reaches 0 → `ApiClosed` (`Handing` when a hand-off is declared); `deadline` passes → `Cancelling` |
| `Cancelling { in_hand, cancel_deadline }` | every call still in hand has its work cancelled at its next cancellation point, not only its reply; its caller is told `drain-window-passed`, an *unanswered* outcome (Unclear: it may or may not have applied, rule 5), never "failed"; the overrun is named in Health. `cancel_deadline` is `cancel_within` (short) past entry, on `Host`, and never later than fabricd's deadline less the reply margin (invariant 6) | the last cancelled call's work has stopped → `ApiClosed` (`Handing` when a hand-off is declared); `cancel_deadline` passes → `WorkStuck` |
| `WorkStuck { calls }` | work that never reached a cancellation point (a blocking syscall, a hung child) still runs; the machine never answers `DRAINED`, and Health names each call whose work didn't stop | its work stops → `ApiClosed` (`Handing` when a hand-off is declared); otherwise fabricd's own stop bound ends the process as a **forced** stop, recorded as such in fabricd's record (`forced: work didn't stop: <calls>`), never as a clean drain |
| `Handing { deadline }` | a product that declares a pre-close hand-off (a resign through the shared Holder, rule 6; a flush) enters it instead of `ApiClosed`, by each of the three edges that empty the API plane: from `ApiDraining`, `Cancelling` or `WorkStuck`. The API listener closes on entering it, so nothing a call started runs while it waits. The machine starts the hand-off and waits, bounded by `handing_within` past entry on `Host`, never later than fabricd's deadline less the reply margin (D m/13557, K m/13574) | it is done → `ApiClosed`; it is Unclear (a resign unanswered: the lease's own expiry bounds it) or `deadline` passes → `ApiClosed` with the hand-off unfinished, and Health's `DRAINED` names why, `hand-off unfinished: <why>` |
| `ApiClosed` | the API listener is closed, and nothing a call started still runs; control still answers | the machine answers `DRAINED` to a Health read, moving to `ControlDrained` in that answer → `ControlDrained` |
| `ControlDrained` | fabricd may stop the process; every Health read hears `DRAINED` again, so a reader that lost the first answer learns it on a fresh connection (J m/19509, m/21697) | `reply_margin` after `DRAINED` was first said, never later than fabricd's deadline: the control listener closes (terminal). It is a time, never a reader's ack, so no reader holds control open |

Events in: `DrainAccepted { within }`, `CallStarted`, `CallEnded`, `StreamEnded`, `DeadlinePassed`,
`WorkStopped`, `CancelDeadlinePassed`, `HandOffEnded`, `HealthRead`. Actions out: refuse, close the API listener, cancel the remaining calls'
work and tell each caller Unclear by name, start the hand-off, answer `DRAINED`, close control. The kernel returns its deadline, read on the `Host` clock, since a laptop may sleep through a drain (rule 3). The window is
`min(drain_window_secs, fabricd's deadline − (cancel_within + handing_within + reply margin))`: fabricd's deadline is the
outer bound, and everything the product does after the window must fit inside it (nested bounds, rule 4; D m/13557).
`DrainAccepted`'s `within` is fabricd's deadline as a span from acceptance, read on `Host` (`DrainRequest.deadline_secs`);
with none named (0), the window is `drain_window_secs`. A deadline at or under `cancel_within + handing_within + reply
margin` leaves no window: the calls in hand go straight to `Cancelling`, and the Drain's answer says so by name,
"fabricd's deadline leaves this product no drain window" (D m/13571), so a fabricd bound too short for the product is
seen as a configuration fact, never as calls cancelled for no reason. Invariants:

1. Control never closes while the API plane holds a call or a stream.
2. Health says `DRAINED` only in `ControlDrained`, so fabricd never stops a product that has work in
   hand.
3. After `Serving`, the API plane admits no new call. The only way back is a new process.
4. A deadline passing is a named end (`drain-window-passed`, an unanswered outcome), never a silent
   drop, a hang, or a call reported failed.
5. Nothing a call started still runs in `ControlDrained`, and a stop with work still running is
   forced, and named (D m/13436, m/13445): fabricd's stop never passes off cut work as a clean drain.
   Every state that waits has a deadline (`deadline`, `cancel_deadline`, the hand-off's
   `deadline`, then fabricd's stop bound), so no drain holds for ever (rule 4).
6. No deadline the machine returns is later than fabricd's own (D m/13557), so the machine answers before fabricd's
   stop, and a forced stop happens only when work really is stuck. It holds by construction, not only when there is
   room (K m/13574): every deadline the machine sets is `min(its own bound, fabricd's deadline − reply margin)`.

### 8.4 Enforcement (E)

<!-- claim: every-product-is-held-to-two-planes -->
**Every product is held to §8 by its gate, without a flag day** (E m/13415).

1. **Static rows in `prova-project-standards`**, in every Herald-gated repo from its next tag:
   `access` never names the instance socket; every descriptor method states `callers`, `permission`
   and (once H's field lands) `ask_within_secs`, within the cap; the control socket's router registers
   only `Lifecycle` (and `Describe` until step 2); a product socket is bound only through the two-plane
   constructor. Each starts as a dated `ends` per repo, then is red by name.
2. **A shared Prova package, `prova-planes`**, run by each product's own hermetic harness against its
   own test daemon, never the host's live Fabric (rule 10). One package, plugged in per product as a
   predicate (rule 2). Rows:
   - a team-signed non-fabricd peer is refused on control (`control-is-fabricd-only`);
   - a peer whose code identity is unreadable is refused on control by name (`peer's code identity unreadable`);
   - on the API plane, a peer whose code identity is unreadable is admitted or refused only as the product's policy
     says, explicitly, never by a default;
   - each plane reads the peer token once, at accept: a request on a connection whose peer pid was reused by
     another process is still judged as the peer that connected;
   - `Lifecycle` and `Drain` are absent from the API plane;
   - a call with no principal is refused;
   - a call whose principal no grant covers is refused or asked, never served;
   - an Ask raised on the API plane carries the plane's principal, not the stamp's claimed lane;
   - a stamp from a peer that is not Agora is refused;
   - fabricd's peer gets `Describe` and is refused a functional call;
   - a drain refuses new API calls, finishes those in hand, and reports `DRAINED` only after the API
     plane is closed;
   - a call holding past the drain window is told Unclear, and its effect, read back by value after
     the stop, is either whole or absent;
   - work that never reaches a cancellation point holds the machine past `cancel_within`
     not-DRAINED, Health names the call, and the stop that follows is recorded forced, by name;
   - a declared hand-off runs after the API plane closes and before `DRAINED`; one left unanswered past its
     bound still drains, and `DRAINED` names it unfinished;
   - no deadline the drain machine keeps is later than fabricd's own, including for a Drain whose deadline is
     shorter than `cancel_within + handing_within`;
   - a Drain whose deadline leaves no window is answered "fabricd's deadline leaves this product no drain window",
     and its calls in hand are cancelled and told Unclear at once.
3. **The archetype** (`anemnez-product`) renders the constructor and the package's wiring (E's owed tag).
4. **Themis** asks at plan and review: which plane, who is judged at accept, and which grant decides
   the call. The answers are recorded in the hearing (E words the question).

**Adoption order:** Minion first (its control surface is built to §8; its gate proves `prova-planes`
before any other product's), then Typhon, then Iris (irisd's Raise, Answer and Get move off the
instance socket). Owed, each with its owner: the constructor (D and H review), -serve's serving
function and `ask_within_secs` (H), `grants_changed()` (I), the static rows,
`prova-planes`, the archetype and the Themis question (E), and the drain machine (D, SHARED row 9).
