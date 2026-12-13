-- Quality gate: every crate here is always publishable, and builds as a consumer receives it.
--
-- The crates are published to Artichoke's Cargo registry, and consumers build from that `.crate`, not from this
-- checkout. So the standards package a copy of the tree and compile each crate from its package alone: a file the build
-- needs but the package leaves out, a path dependency without a version, or a manifest field the registry refuses is
-- red here, never at publish time.
--
-- Every version in that copy is a number nobody publishes, so each crate builds on its siblings as they are here,
-- whatever is published. No change raises `workspace.package.version` to pass: Herald releases the next free number.
--
-- Nothing is uploaded. Publishing is the release's job, after a green gate.

require("project-standards").package {}
