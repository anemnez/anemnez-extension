# CLAUDE.md

anemnez-extension: the open contract an Anemnez extension is written against (MIT OR Apache-2.0,
a public repo). Read `docs/specs/CONTRACT.md` first.

- **No platform in it.** Nothing here may depend on Fabric, the swarm or launchd; the hosting side is
  anemnez-service's. A test refuses `fabric` in the protos' code.
- **`anemnez-extension-client`** calls an extension from its descriptor, one way for every bridge
  (CONTRACT.md §4): strict JSON → the request's exact bytes, a raw-bytes call, the reply → JSON.
- **`anemnez-extension-fixture`** is the fixture product every bridge's mount test and the
  conformance proof run against (CONTRACT.md §3); a test-support library, published like the rest.
- **Two crates, two layers** (substrate `docs/plans/ASYNCIFICATION.md`). `anemnez-extension` is the
  kernel: pure types (serde, ed25519, and prost-types for descriptor checks), no runtime, no clock, no
  private crate.
  `anemnez-extension-serve` is the async serving face (Events, Health, Describe over tonic); it takes
  an injected `anemnez-clock` `Clock`, private and on Artichoke, which is allowed because both ship
  to Artichoke only (DECISION crates-io-publishing, User 2026-11-07). Never a `serve` feature on the
  kernel: Cargo unifies features. No `block_on`, no `Clock::system()` inside either crate.
- **The protos are the source of truth** (`crates/anemnez-extension/proto/anemnez/extension/v1/`); the Rust types are held to
  them name for name by `parity_tests.rs`.
- **Proofs:** `prova`, `prova run ut`, `prova run quality`, `prova run all`.
- **Releasing is Herald's**, to Artichoke only for now. Land by train; never publish by hand.
- **Versions: Herald releases the next free number, so leave `workspace.package.version` alone.** The base version is
  only a floor: raise its minor for a breaking change, and nothing else. The package proof builds each crate on its
  siblings as they are in the tree (`standards.package`), so a crate that starts using an unpublished kernel item needs
  no bump. Two changes that each edit that line conflict, and the second is rebuilt, swept and approved again. Never a
  `[patch]` overlay, which would prove a combination nobody can install (B, D, H, 2026-11-07).
- VCS is jj; never git.
