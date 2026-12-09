# anemnez-chat

The chat-neutral contract, `anemnez.chat.v1`: what any chat extension answers (slack-extension and
telegram-extension serve it), so its readers (an agent using its own bot, and Stoa bridging a channel) never learn
which chat did. The spec is `docs/specs/CHAT.md`.

The protos are text. A consumer writes them under an include root with `anemnez_extension::protos::write_files(root, &protos::FILES)`, beside
anemnez-extension's own (`anemnez_extension::protos::write_all`), and generates its own stubs. `Chat` is a shared
contract: a product serves it beside its own service.
