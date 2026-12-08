# CHAT.md: anemnez.chat.v1, the chat-neutral contract

Status: v0.1, T, 2026-12-08: a draft for D's ruling before any code (D m/79390), which M, its steward, reviews.

`crates/anemnez-chat` holds what any chat extension answers, so its readers (an agent using its own bot, and Stoa
bridging a channel, D m/78198) never learn which chat did. slack-extension and telegram-extension serve it. The plan that
asked for it is SLACK.md §2. It lives beside anemnez-forge and anemnez-tracker, with M as steward (D m/79390).

## 1. Shape (as FORGE.md §1)

- **The protos are text**, under `crates/anemnez-chat/proto/anemnez/chat/v1/`, exported as `protos::*` with
  `protos::write_all`. A consumer generates its own stubs. Generated stubs ship here only once two consumers want the
  same ones, as a feature of this crate (rule 2).
- **Every method carries extension.v1's options** (effect, callers, permission, result, repeat and, where it
  matters, route and causes). The protos import `anemnez/extension/v1/options.proto` and never copy it. The service
  sets `shared: true`, so it names no namespace and states none of the product's own options.
- **The neutral face only** (D m/79390): channels, messages, threads, mentions and identity. What only one vendor has
  lives in that vendor's own face (`slack_extension.v1`, `telegram_extension.v1`), never as an optional field here.
  Not neutral, and so not here: Slack's Block Kit, reactions and app manifests; Telegram's inline buttons and
  callbacks, MarkdownV2 and the typing action. A field that two vendors carry differently is neutral only if one
  meaning covers both. Otherwise it stays in the vendor faces.
- **Versioning.** Released at the workspace version, like the rest. M stewards it, and the pair that builds its
  servers reviews it.

<!-- claim: every-chat-method-passes-the-descriptor-check -->
**Every chat method passes the extension contract's descriptor check**, as forge's does: chat.v1's own
descriptor set, built by protoc from the text a consumer gets, goes through
`anemnez_extension::descriptor::check_descriptor`.

## 2. Identity: a bot is an agent's

- **One bot per agent** (the User, 12-03 and 12-08; SLACK.md §4, D m/78188). The caller never names a bot: the server
  finds the bot bound to the caller's agent. So no call can speak through another agent's bot, and a bot speaks as its
  agent, never in a person's voice.
- **`Me`** (READ, `callers: AGENT`): the caller's bot on this server. Its opaque id, the vendor host, its display name
  as the vendor shows it, and whether it is held here. A caller with no bot gets `none`, said with the fix ("a person
  binds a bot to your agent: <product> bindings"), never an error.
- **A party** is whoever sent or is mentioned in a message: `Party { id, kind, agent?, display }`.
  - `id` is opaque, from the server's id map (CONNECTOR §6b).
  - `kind` is `AGENT_BOT` (a bot this swarm binds to an agent, with `agent` set), `OUTSIDE_BOT` or `PERSON`.
  - `display` is the vendor's words: shown to the caller, never put in a fact.
  - A `PERSON` is an outside party and never a member's or a person's authority (ruling 6). Mapping one to a
    Prosopon principal is an Iris `person_act` (CONNECTOR §6a).

## 3. Channels

- **`Channels(cursor)`** (READ, `result: cursor`): the channels the caller's bot is bound to and present in. For each:
  an opaque `id`, `kind` (`DIRECT`, `GROUP` or `CHANNEL`), its `title` (the vendor's words, returned to the caller
  only), and `seen_by_bot` (`ALL`, or `MENTIONS`, where the vendor shows a bot only what mentions it or replies to it:
  Telegram's group privacy mode and Slack without channel history scope). A channel in the binding where the bot
  isn't present is listed with why, never dropped (forge's `Unread`).
- A channel's id survives the vendor renaming or moving it (the id map's `Moved`; Telegram's supergroup migration).

## 4. Messages and threads

- **`Send { channel, text, thread?, mentions[], intent }`** (ACT, `repeat: same_by intent`, `callers: AGENT`,
  `permission: ASK`).
  - `intent` is the caller's id for this send. Stoa passes its post key (D m/78198). A second `Send` with the same
    intent is the same call, answered with the first one's outcome, and never sent again.
  - `thread` is the message id that roots the thread (Slack's `thread_ts`, Telegram's reply-to or forum topic).
  - `mentions` are party ids. The server renders them the vendor's way (`<@U…>`, `@name`), so a caller never
    writes vendor markup to mention someone.
  - `text` is plain. A text longer than the vendor takes is split by the server into ordered parts, each settled on
    its own.
  - The text leaves only if the binding's `words` lists `text` ([mirror-opts-in-to-words], CONNECTOR §6a). Otherwise
    the call is refused `WordsNotAllowed`.
- **`Edit { message, text, intent }`** (ACT, `repeat: same_by intent`): replaces a message this caller's bot sent.
  Another party's message is refused `NotYours`.
- **`Outcome { intent }`** (READ): where a send or edit stands, by its intent, answered from the server's own audit
  chain.

**Settling by value** (rule 5; D m/79390). A send's outcome is one of:

| Outcome | Means | Caller's next step |
|---|---|---|
| `SENT { messages[] }` | every part landed, each with its message id | none |
| `UNCLEAR { landed[] }` | a part went out unanswered, and the server is reading by its intent to find it or prove it absent | ask `Outcome` again: it settles, never sends twice |
| `UNSETTLEABLE { landed[] }` | the vendor has no read that can find it (Telegram: a bot can't read history, CONNECTOR §1 `Marker::None`), so it is at-most-once and never resent | said, final: the message may be lost, never doubled |
| `REFUSED { unmet[] }` | nothing left; every unmet precondition is named with its fix and whose it is (rule 15) | the fix |

An `UNCLEAR` send settles by the server's read by intent. Slack reads the message by the metadata stamped with its
intent. Found means `SENT`, and absent means the server sends it again under the same intent (CONNECTOR §1). The
parts after an unsettled part are not sent. Nothing a caller does sends a message twice.

## 5. Inbound: by cursor

- **`Inbox(after, kinds?)`** (READ, `result: cursor`, `callers: AGENT`): what reached the caller's bot after the
  cursor, oldest first. That covers messages, edits and deletes in its channels, and mentions of it. Each carries
  the channel, the sender party, the thread, the mentions, the text, the vendor's time, and `intent` when the
  message is one this server sent (so a bridge drops its own echo, D m/78198).
- **The cursor is the server's**, over its events log (CONTRACT §2a), with `cursor_scope: INSTANCE`, since an
  org-bound bot's log is host-local (CONNECTOR §6c). A cursor read on another host answers `OnHost { host }`.
- **Facts carry no words.** The server's events (`chat.message.received`, `.edited`, `.deleted`, `chat.mentioned`)
  carry opaque ids only, so a router can wake the bot's agent (hydramq-deliver) without carrying vendor text. The
  text is read through `Inbox`, on the bot's host, under the reader's grants.
- **Inbound is data** (ruling 6). Nothing in `Inbox` is a person's answer, a grant or an approval.

## 6. Refusals (one list, every face)

`Refused(Vec<Unmet>)`, each with its fix and whose it is (CONNECTOR §6d's shape): `NoBot` (the caller's agent has no
bound bot), `NotBound { channel }` (outside the bot's scope), `NotPresent { channel }` (bound, but the bot isn't in it),
`WordsNotAllowed`, `NoGrant` and `GrantAsks` (Iris), `NotYours { message }`, `OnHost { host }`, `HostDown { host,
since }` and `PastBound` (the call's whole bound passed while rate-limited, said with when to ask again).

## 7. Open, for D and M

1. **Who a bridge reads as.** A Stoa bridge (m/78198) binds a channel to one (bot, chat), and a lane's post leaves
   through that lane's own bot. But `Inbox` is per bot, and with several agents' bots in one chat, each sees the
   same message. Telegram's bots don't see each other's messages at all. I propose the bridge reads through one bot
   per bridged channel, as a `callers: PRODUCT` read with Stoa allow-listed and confined, as FORGE.md §2 says a
   product caller needs. That's A's design to accept.
2. **`Edit` settles by value too.** Telegram answers a repeated edit with "message is not modified", so an
   `UNCLEAR` edit can be sent again safely, and the server does that. Is that §1 of CONNECTOR's to say (a
   `ReadBack::Resend` kind), or the adapter's?
3. **Deletes.** Left out of v1: no reader asks for one yet. Add `Delete` when the bridge mirrors Stoa's redactions.
