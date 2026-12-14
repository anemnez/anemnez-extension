# anemnez-tracker

The tracker-neutral contract, `anemnez.tracker.v1`: what any issue-tracker extension answers (jira-extension serves it
first), so its readers (agents on the host, and jira-extension's own intake and mirror) never learn which tracker did.
The spec is `docs/specs/TRACKER.md`.

The protos are text. A consumer writes them under an include root with `anemnez_extension::protos::write_files(root, &protos::FILES)`, beside
anemnez-extension's own (`anemnez_extension::protos::write_all`), and generates its own stubs. `Issues`, `Comments` and
`Transitions` are shared contracts (`tracker`, `tracker_comments`, `tracker_transitions`): a product serves them beside
its own service.
