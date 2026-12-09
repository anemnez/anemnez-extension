//! The forge-neutral contract, `anemnez.forge.v1` (github-extension INIT.md §2a): what any forge answers, so its readers
//! (Horai, Ergon, Substrate scripts) never learn which forge did. Served by github-extension today and by
//! gitlab-extension when it comes; read by Horai first. Its contract seats are D and E, beside M (REVIEW.toml).
//!
//! The protos are text, as anemnez-extension's are (M, on m/69554): a consumer writes them under an include root with
//! `anemnez_extension::protos::write_files(root, &protos::FILES)`, beside [`anemnez_extension`'s own](https://docs.rs/anemnez-extension) (`options.proto`, which
//! every method imports, never copied here), and generates its own stubs. Generated stubs ship here only once two
//! consumers want the same ones, as a feature of this crate, never a second copy (rule 2).
//!
//! Phase 1 is Discovery; phase 2's PullRequests is its own contract, `forge_prs`. Reviews, Checks and Statuses follow as
//! their own reviewed changes.

/// The contract's protos, as text.
pub mod protos {
    pub const DISCOVERY: &str = include_str!("../proto/anemnez/forge/v1/discovery.proto");
    pub const PULL_REQUESTS: &str = include_str!("../proto/anemnez/forge/v1/pull_requests.proto");

    /// Where each proto sits under an include root, as `import` names it.
    pub const FILES: [(&str, &str); 2] =
        [("anemnez/forge/v1/discovery.proto", DISCOVERY), ("anemnez/forge/v1/pull_requests.proto", PULL_REQUESTS)];

    /// Write every proto under `root`. Kept one release (J m/81079: its removal would break a patch); write with
    /// `anemnez_extension::protos::write_files(root, &FILES)`, the one writer, which stamps what it writes.
    ///
    /// # Errors
    /// The filesystem's.
    #[deprecated(note = "write with anemnez_extension::protos::write_files(root, &FILES), the one writer")]
    pub fn write_all(root: &std::path::Path) -> std::io::Result<()> {
        FILES.iter().try_for_each(|(path, text)| {
            let file = root.join(path);
            file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&file, text))
        })
    }
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
