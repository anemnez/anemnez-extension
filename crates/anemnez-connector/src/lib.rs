//! The kernels an extension that speaks to an outside service shares (docs/specs/CONNECTOR.md).
//!
//! github-extension and jira-extension each adapt these: one implementation (rule 2), pure and sync (rule 1),
//! on Host time throughout (rule 3), so a fence or a vendor's wait survives a laptop lid closing.

pub mod buckets;
pub mod call;
pub mod decide;
pub mod idmap;
pub mod rate;
/// One long-lived vendor socket per bot: ask, open, keep, ack, close (CONNECTOR.md §5a).
pub mod stream;
pub mod token;
pub mod watch;
