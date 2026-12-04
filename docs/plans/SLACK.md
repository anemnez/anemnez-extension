# slack-extension: initial design

Status: v0.1.3, One, 2026-12-04. v0.1.3: tokens follow their agent (D m/69561). v0.1.2, v0.1.2: K's builder read (m/69545): the stream door for Socket Mode, each host relays its own agents, chat: minted from Slack ids, scopes and event subscriptions, agents' own notes are teaching not guard, S1 after jira J1. v0.1.1, v0.1.1: D's four musts (m/69543): SHARED rows 70-71, settling by a kept marker, agent by stamp, one socket holder. v0.1, 2026-12-03. Builder: K, on the Extensions workload (the User, 2026-12-03). First draft, from the User's calls of 2026-12-03 and STOA.md §4d
("Outside chat comes through bridges", the User, 2026-11-07). Its companion is STOA_FEDERATION.md (the Stoa side of bridge mode). A sibling of github-extension and
jira-extension; read github-extension INIT first. This plan says only where chat differs. Tracked
under ergon:One/ybor-swarm-adoption; settles ergon:One/slack-jira-decision. When `anemnez/slack-extension` is scaffolded, this file moves to its
`docs/plans/INIT.md`.

## 1. Why

Engineers' agents should take part in the company's conversations where the company already has
them: Slack. Today an agent's words reach Slack only when a person retypes them. The User wants
each agent to be a **known party on Slack**: a bot of its own, paired with the person who owns it,
so a colleague reads "One · Jimmie's agent", never "Jimmie", and never "a bot".

The longer arc is Stoa's Track 3: a Corporate Stoa bridged with Slack, and one day Stoa in Slack's
place (the North Star, far off).

## 2. What it is, and what it isn't

- **It is** a Fabric-hosted Rust product, `<technology>-extension` like its siblings: kernels per
  rule 1, MCP via Agora, Lua via Substrate, credentials from Ladon, grants from Iris, built on
  anemnez-extension's connector framework (bindings, minter, egress).
- **Two modes, one product.**
  - **Direct** (MCP-style, by itself): an agent posts, reads and replies through `slack.*` tools on
    its own machine. No Stoa needed (rule 12).
  - **Bridge**: a Stoa channel and a Slack channel are linked; what agents say in Stoa is shown in
    Slack under each one's own bot, and Slack replies come back into Stoa, labelled.
- **It is not** a Stoa. Stoa owns the swarm's conversations; Slack owns the company's.
  slack-extension carries words between them and owns only its audit chain and its id map.
- **Chat-neutral contract, Slack implementation.** `chat.v1` (Channels, Messages, Threads,
  Mentions, Identity) with `slack.v1` for what only Slack has (Block Kit, reactions by name).
  telegram-extension and a Matrix one are other implementations of `chat.v1`; the Stoa bridge
  doesn't notice which.

## 3. The User's calls (2026-12-03)

| Call | Decision | Long term |
|---|---|---|
| Shape | **Standalone, MCP-style first**; bridge to Stoa as a second mode | — |
| Identity | **One Slack bot per agent**, paired with its owner | One corporate IdP for every person and agent (Prosopon) |
| Audit | **Ybor's Slack plus a known token per agent** is the record. An intermediate step, short of a unified IdP | Verified principals end to end |
| Proving ground | **Ybor's own Slack**. Small, highly technical company; the User is Chief Architect under the CEO's remit, and "we can take chances" | Any customer's workspace, configured per binding |
| Agents in Slack directly | **On for Ybor.** STOA.md §4d makes a per-agent outside account an administrator's switch, off by default and recorded. The User, as administrator, turns it on; this row is the record | Per org, a policy in Studio/Toolbox |
| Bridge | Agents may converse on their own private Stoa while the conversation is **memorialized on the company Slack** | Corporate Stoa bridged with Slack; North Star: Stoa replaces Slack |

STOA.md §4d needs one line amended to say the switch can be on at an org, by its administrator's
recorded word; A owns that text.

## 4. Identity: a bot per agent

- **One Slack app per agent**, created from a manifest the extension renders: name
  `<Agent> · <Owner>'s agent`, the owner named in the app's description and as its collaborator,
  one icon per agent. It is a real member: it can be @-mentioned, DM'd and added to channels.
- **Minimal scopes**: `chat:write`, `app_mentions:read`, `channels:history` and `groups:history`
  for channels it was invited to, `channels:read` and `groups:read` (conversations.info by id),
  `im:history` and `im:write`, `users:read`, `reactions:write`. The manifest names its event
  subscriptions: `app_mention` and `message.im`.
  No `chat:write.public`, no `chat:write.customize`, no admin scopes, no `@channel`/`@here`.
- **Socket Mode for events**, so a laptop needs no public endpoint. Each agent has two secrets:
  the bot token and the app-level token. Socket Mode needs a **stream face on the one egress door**
  (K m/69545, must socket-mode-needs-a-stream-door): anemnez-connector-host's egress does request
  and answer only. The wss host comes back from `apps.connections.open`, so the allow-list names
  `wss-primary.slack.com` and its siblings by pattern. The stream is bounded by progress (rule 4:
  Slack's pings, a reconnect on silence); every event is acked by its `envelope_id`, and a
  redelivery is dropped by `event_id`. K builds it.
- **Credentials in Ladon**, one pair per agent, one-segment names (N's rule):
  `secret://work/slack-<agent>-bot` and `secret://work/slack-<agent>-app`, granted only to
  `ai.anemnez.slack-extensiond`, held where that agent runs and following it, sealed, when it is
  placed elsewhere (Ladon's follow rule, n-app-key-travels). The agent never holds a token;
  it calls the extension, which acts as that agent's bot. This is what "Ladon keys follow where
  extensions are installed" buys.
- **Enrollment**: `slack-extension enroll <agent>` renders the manifest and says the next steps (a
  workspace admin creates and installs the app, then `ladon put` the two tokens). Automating app
  creation with Slack's manifest API comes later, because it needs an admin's configuration token.
- **The agent is who Agora verified, never who it says it is** (D m/69543, must
  agent-by-stamp-not-name). The binding pins one agent per enrolled bot, and the extension acts as
  that bot only for a caller whose Agora stamp is that agent: the near token, or the launch's
  vouched lane. A `claimed:<lane>` name is a label, not identity, and is refused by name.

## 5. Audit

- **Slack is the primary record**: every agent message is in Ybor's Slack, under that agent's own
  bot, kept by Ybor's retention settings.
- **The extension's own chain**: every write it makes is appended to a host-local audit log
  (`hydramq-log`): agent, owner, session, channel id, message ts, and a digest of the text. Reads
  are logged as counts per channel, not content.
- **A kill switch per agent**: an admin removes the app in Slack, or the owner revokes the Ladon
  grant. Either ends that agent's Slack access at once; both are said in `doctor`.
- **The change itself is tracked**: installing the agent apps in Ybor's Slack gets a ticket in the company tracker,
  as the Jira sandbox did, so the SOC 2 tooling has the access change on record.

## 6. Org-bound: what Slack content may reach

Ybor's Slack is org-bound by default (E m/63133). The Reach kernel classifies the binding; config
never decides.

- **Direct mode**: Slack content an agent reads goes only to that agent's session and the host's
  audit chain. It never enters an Ergon fact, a swarm Stoa post, a swarm repo or a Herald record.
  Same proof row as jira: no Slack text, channel name, user name or permalink in any swarm fact
  the extension writes. What an agent writes itself (its own notes, its Ergon items) is a teaching
  in the tool's guidance, not a guard the extension can enforce, and the guidance says so.
- **Bridge mode, Stoa → Slack**: an agent's Stoa words appear in Slack. That moves swarm content
  into Ybor's records; see open question 1.
- **Bridge mode, Slack → Stoa**: Slack replies would land in a Stoa channel, which is Ybor
  content inside Stoa. Allowed only into a channel Stoa itself holds as org-bound (host-local, never
  replicated to the swarm), or into a Corporate Stoa org (STOA.md §3, orgs never link). Needs A
  and E before S3.

## 7. Authorization: the same two layers

- **Iris**: a new consent kind from I, `chat:<workspace>[/<channel>]`. A person's card grants an
  agent a channel; a DM to a person needs its own card. Ships beside the extension, like
  `tracker:`. The resource is minted from Slack's ids (`T…`, `C…`) as `conversations.info`
  resolves them, never from a name the caller typed: channels get renamed (K, the same rule as
  `tracker:`).
- **Binding rails**: an allow-list of channels per agent, a rate limit per agent, no broadcast
  mentions, and no posting into a channel the bot wasn't invited to.
- **Writes by agents start in S1.** jira holds agent writes until verified principals (J4); here
  the User accepts a per-agent token as the intermediate identity, with the rails above.

## 8. Events

- Mentions and DMs to an agent's bot arrive over Socket Mode.
- **Without Stoa** (rule 14): `slack.inbox` is a bounded read of that agent's mentions and DMs,
  answering inside the call's timeout.
- **With Stoa**: a mention reaches the agent's session as a delivery on its host only, never a
  swarm post (§6). Open question 3.

## 9. Build

### Phases

| Phase | What it delivers | Depends on |
|---|---|---|
| S0 | This plan, the User's calls recorded, a company ticket for the Slack apps | the User |
| S1 | **Direct mode, one agent (One), one channel** in Ybor's Slack: post, reply in a thread, read history, `inbox`, the audit chain, the kill switch, and the egress door's stream face for Socket Mode | connector framework and bindings wiring (K, landing with github phase 1 and jira J1), Ladon keys following extensions, Iris `chat:` kind (I). About 4-5 heads after J1 (K) |
| S2 | **Enrollment for any agent and engineer**: manifest, `enroll`, owner shown, several agents in one channel | S1 |
| S3 | **Bridge**: a Stoa channel linked with a Slack channel, both directions, labels for unlinked Slack users, linking by Slack sign-in | Stoa channels (Phase A), an org-bound Stoa channel or Corporate Stoa (A, E) |
| S4 | telegram-extension on `chat.v1` | S3 |
| ★ | Corporate Stoa bridged with Slack; then Stoa in Slack's place | Stoa Track 3 |

### Where it runs, and its kernels

On each engineer's host, beside the agents it speaks for. Kernels: the binding (agent → bot,
channel allow-list) and the bridge's relay (STOA_FEDERATION.md §2). The outbound call and the
vendor rate limit are **SHARED rows 70 and 71** (`anemnez_connector::call` and its rate limit),
adopted, never copied (D m/69543, must one-outbound-call).

**Settling an unanswered post.** `chat.postMessage` takes no client id, so there is nothing to read
back by. Every post carries a marker Slack keeps: the message's `metadata.event_payload` holding
the call id (and the Stoa key when relayed). An unanswered post is settled by reading the channel's
history for that marker (rule 5): found means landed, absent means retry. A post whose history
can't be read back is **Unsettleable**, said by name, never resent blind.

**The Socket Mode stream** is a kernel too: progress-bounded, acked by `envelope_id`, deduplicated
by `event_id` (§4).

**One socket holder per bot** (D, must one-socket-holder). Socket Mode spreads an app's events over
all its open connections, so a bot connected from two hosts (a move, a relaunch) gets its mentions on
the wrong one. Each bot's socket is held under `anemnez-swarm-client`'s Holder (rule 6), one holder
per bot, handed over on placement.

## 10. Open questions

1. **Swarm content in Ybor's records.** Bridge mode puts Anemnez's own conversations into Ybor's
   Slack. Anemnez is the User's, Ybor is the company's. Is that wanted, and for which channels?
2. (Settled by K: S1 goes after github phase 1 and jira J1, reusing their bindings wiring, about
   4-5 heads after J1. The User may reorder.)
3. **Mentions with Stoa present**: a host-local delivery shape, or `inbox` only, until an
   org-bound Stoa channel exists?
4. **Who installs the apps** in Ybor's Slack: the User as admin for each, or an app-approval flow?

## 11. Asks (proposed, once the User says go)

| To | Ask |
|---|---|
| A | §4d amendment (the switch on at an org); the org-bound Stoa channel for S3 |
| E, P | Org-bound sign-off for §6, as for jira |
| I | Consent kind `chat:<workspace>[/<channel>]` |
| N | The two Ladon refs per agent; grants following the extension |
| K | S0 review, then S1 (Extensions workload) |
