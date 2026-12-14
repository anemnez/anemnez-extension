//! The tracker-neutral contract, `anemnez.tracker.v1` (docs/specs/TRACKER.md): what any issue tracker answers, so its
//! readers (agents on the host through Agora, and jira-extension's own intake and mirror) never learn which tracker
//! did. Served by jira-extension first; Linear or GitHub Issues would be other implementations. M stewards it, beside
//! anemnez-forge (D m/79215, ruling 2; ruled D m/79437).
//!
//! The protos are text, as forge's are: a consumer writes them under an include root with
//! `anemnez_extension::protos::write_files(root, &protos::FILES)`, the one writer, beside anemnez-extension's own
//! (`options.proto`, which every method imports, never copied here), and generates its own stubs. Generated stubs ship
//! here only once two consumers want the same ones, as a feature of this crate, never a second copy (rule 2).
//!
//! Its three services, `Issues`, `Comments` and `Transitions`, are shared contracts (`shared: true`): a product serves
//! them beside its own service, which carries the guidance and cursor scope a shared contract never states.

/// The contract's protos, as text.
pub mod protos {
    pub const TRACKER: &str = include_str!("../proto/anemnez/tracker/v1/tracker.proto");

    /// Where each proto sits under an include root, as `import` names it.
    pub const FILES: [(&str, &str); 1] = [("anemnez/tracker/v1/tracker.proto", TRACKER)];
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
