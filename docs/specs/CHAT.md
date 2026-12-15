# CHAT.md: anemnez.chat.v1, the chat-neutral contract

Status: v0.2, T, 2026-12-08. v0.2 takes D's ruling on v0.1 (m/79470): its must [absent-only-past-the-bound], an
intent per part, and §7's three answers. It also takes M's approval with its shoulds (m/79493): [unsettleable-only-if-it-left],
[inbox-on-the-leaf], a claim for each promise ([claims-for-each]) and what `permission` means. v0.1 was the draft for
D's ruling before code (D m/79390), with M, its steward, reviewing.

`crates/anemnez-chat` holds what any chat extension answers, so its readers (an agent using its own bot, and Stoa
bridging a channel, D m/78198) never learn which chat did. slack-extension and telegram-extension serve it. The plan that
asked for it is SLACK.md §2. It lives beside anemnez-forge and anemnez-tracker, with M as steward (D m/79390).

## 1. Shape (as FORGE.md §1)

- **The protos are text**, under `crates/anemnez-chat/proto/anemnez/chat/v1/`, exported as `protos::*` with
  `protos::FILES`, written by `anemnez_extension::protos::write_files`, the one writer. Slack and Telegram serve the
  same stubs, so they ship here as the `stubs` feature (M m/83792, rule 2): `pb`, the `Chat` server trait, its client,
  the messages, and `pb::FILE_DESCRIPTOR_SET` for the serving product's Describe. It's off by default, so a reader of
  the protos alone takes no tonic. With `stubs` on, the consumer's build runs protoc, as anemnez-extension's own does
  (J's [protoc-on-the-reader], m/83923): a serving product's build already has it.

<!-- claim: chats-stubs-are-chat-v1-whole -->
**The stubs are chat.v1 whole.** The `stubs` feature's descriptor set names the Chat service with every method the
proto declares, its server and client are there, and a message round-trips.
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

<!-- claim: another-agents-bot-is-unreachable -->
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
  `permission: ASK`). `ASK` is the extension's suggestion for a caller with no grant of its own, as FORGE's methods
  state theirs. A send runs under the caller's Iris grant for the channel, which asks a person only where that grant
  says to, never on every send.
  <!-- claim: one-intent-is-sent-once -->
  - `intent` is the caller's id for this send. Stoa passes its post key (D m/78198). A second `Send` with the same
    intent is the same call, answered with the first one's outcome, and never sent again.
  - `thread` is the message id that roots the thread (Slack's `thread_ts`, Telegram's reply-to or forum topic).
  - `mentions` are party ids. The server renders them the vendor's way (`<@U…>`, `@name`), so a caller never
    writes vendor markup to mention someone.
  - `text` is plain. A text longer than the vendor takes is split by the server into ordered parts. Each part's
    intent is the send's intent and the part's index (`<intent>#<n>`, from 0), so a split send settles part by part
    (D m/79470). `landed[]` names the parts by index.
  - The text leaves only if the binding's `words` lists `text` ([mirror-opts-in-to-words], CONNECTOR §6a). Otherwise
    the call is refused `WordsNotAllowed`.
- **`Edit { message, text, intent }`** (ACT, `repeat: same_by intent`): replaces a message this caller's bot sent.
  Another party's message is refused `NotYours`.
- **`Outcome { intent }`** (READ): where a send or edit stands, by its intent, answered from the server's own audit
  chain.

<!-- claim: each-outcome-is-reached-by-its-row -->
**Settling by value** (rule 5; D m/79390). A send's outcome is one of:

| Outcome | Means | Caller's next step |
|---|---|---|
| `SENT { messages[] }` | every part landed, each with its message id | none |
| `UNCLEAR { landed[] }` | a part went out unanswered, and the server is reading by its intent to find it or prove it absent | ask `Outcome` again: it settles, never sends twice |
| `UNSETTLEABLE { landed[] }` | a part **left** and went unanswered, and the vendor has no read that can find it (Telegram: a bot can't read history, CONNECTOR §1 `Marker::None`), so it is at-most-once and never resent | said, final: the message may be lost, never doubled |
| `REFUSED { unmet[], landed[] }` | the rest didn't leave; every unmet precondition is named with its fix and whose it is (rule 15), and the parts that landed before it are in `landed[]` (empty when nothing left) | the fix, for what didn't leave |

<!-- claim: a-refusal-names-what-stood -->
**A refusal names what stood** (rule 5; M m/86235). A split send refused after some of its parts landed is
`REFUSED` with those parts in `landed`, in part order as `SENT`'s are: they stand, only the rest is refused, and a
caller never sends a landed part again. `landed` is said by value, as `UNCLEAR` and `UNSETTLEABLE` say it.

<!-- claim: absent-only-past-the-bound -->
An `UNCLEAR` send settles by the server's read by intent. Slack reads the message by the metadata stamped with its
intent. Found means `SENT`. **Absent counts only once the original call's whole bound has passed**
([absent-only-past-the-bound], D m/79470). Before then, a send still in flight could land after the read, so an
earlier absent is read again, never sent again. Absent past the bound means the server sends it again under the same
intent (CONNECTOR §1). The parts after an unsettled part are not sent. Nothing a caller does sends a message twice.

<!-- claim: unsettleable-only-if-it-left -->
**`UNSETTLEABLE` is only for a part that left** ([unsettleable-only-if-it-left], M m/79493). A part that never
left is absent by value: the connection refused, a 429 with its `retry_after`, or a 4xx refusal. That part settles
as a retry, after the rate machine's wait and inside the call's bound, or as `REFUSED`. It is never `UNSETTLEABLE`,
so a rate limit never reads as "may be lost". In CONNECTOR §1's terms, only `Unclear` (written, unanswered) on a
`Marker::None` kind is `Unsettleable`, and `NotSent` never is.

**An edit is safe to resend.** `Edit` writes a named target state (this text), so an `UNCLEAR` edit settles by
sending it again (D m/79470, §7.2): Telegram answers "message is not modified" when it is already there. That
read-back kind is CONNECTOR §1's, declared by each method and never an adapter's own logic, and it is the same kind
as TRACKER's `Apply`. Edit declares it in its own options, `target_from: message` and `settle: RESEND` (CONNECTOR
§1, [a-target-state-write-settles-by-resending]), and Send declares neither, so a send is never resent.

## 5. Inbound: by cursor

<!-- claim: an-echo-carries-its-intent -->
- **`Inbox(after, kinds?)`** (READ, `result: cursor`, `callers: AGENT`): what reached the caller's bot after the
  cursor, oldest first. That covers messages and edits in its channels, and mentions of it. Each carries
  the channel, the sender party, the thread, the mentions, the text, the vendor's time, and `intent` when the
  message is one this server sent (so a bridge drops its own echo, D m/78198).
<!-- claim: an-inbox-cursor-is-a-position-by-value -->
- **The cursor is a position in the server's embedded hydramq-log**, by value (rules 7 and 12; [inbox-on-the-leaf],
  M m/79493; M m/88154). It's the same log that `Outcome`'s audit reads, never a cursor of the adapter's own. `next`
  is opaque to the caller and names the instance and the log position after the last item read. No marks are kept
  for it: `Inbox` is a read the agent drives, with no ack and no redelivery, so a mark would hold nothing the position
  doesn't. The SDK's cursor face (CONTRACT §2a) is for a consumer that commits, such as a router waking agents on the
  facts below. `cursor_scope: INSTANCE`, since an org-bound bot's log is host-local (CONNECTOR §6c).
  - **A position past retention is said, never shown as nothing new.** When `after` names a position the log no
    longer keeps, the reply starts where the log now starts, and `said` names what was missed and where the log now
    begins.
  - **A position past the log's end is said the same way** (J m/88263). It is from a log that was wiped or restored
    from an older copy, so it would otherwise read as nothing new for ever: `said` names the log's end, and the reply
    starts from the log's start.
  - **Another host's cursor answers `OnHost { host }`** today. That is where the location-agnostic read lands later
    (any replica answering one cursor): the cursor carries its instance, so its form widens without breaking.
- **A bridge reads through one bot** (D m/79470, §7.1). A Stoa bridge binds a channel to one (bot, chat) and reads
  that channel's inbound through that one bot, as `ChannelInbox(channel, after, kinds?)`. Its read is `callers: PRODUCT`, Stoa allow-listed and confined, and
  read only. Posts still leave through each lane's own bot, never the reading bot. A owns the bridge side.
<!-- claim: a-chat-fact-carries-no-words -->
- **Facts carry no words.** The server's events (`chat.message.received`, `chat.message.edited`, `chat.mentioned`)
  carry opaque ids only, so a router can wake the bot's agent (hydramq-deliver) without carrying vendor text. The
  text is read through `Inbox`, on the bot's host, under the reader's grants.
- **Inbound is data** (ruling 6). Nothing in `Inbox` is a person's answer, a grant or an approval.

## 6. Refusals (one list, every face)

`Refused(Vec<Unmet>)`, each with its fix and whose it is (CONNECTOR §6d's shape): `NoBot` (the caller's agent has no
bound bot), `NotBound { channel }` (outside the bot's scope), `NotPresent { channel }` (bound, but the bot isn't in it),
`WordsNotAllowed`, `NoGrant` and `GrantAsks` (Iris), `NotYours { message }`, `OnHost { host }`, `HostDown { host,
since }` and `PastBound` (the call's whole bound passed while rate-limited, said with when to ask again).

## 7. Ruled (D m/79470)

1. **A bridge reads through one bot** per bridged channel, as a `callers: PRODUCT` read with Stoa allow-listed and
   confined. Posts leave through each lane's own bot (§5).
2. **An edit settles by resending**, as CONNECTOR §1's read-back kind for a write to a named target state (§4). K
   adds it.
3. **No `Delete` in v1.** Add it when the bridge mirrors Stoa's redactions.
