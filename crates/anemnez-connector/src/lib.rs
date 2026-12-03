//! The kernels an extension that speaks to an outside service shares (docs/specs/CONNECTOR.md).
//!
//! github-extension and jira-extension each adapt these: one implementation (rule 2), pure and sync (rule 1),
//! on Host time throughout (rule 3), so a fence or a vendor's wait survives a laptop lid closing.

pub mod call;
pub mod decide;
pub mod idmap;
pub mod rate;
pub mod token;
pub mod watch;
