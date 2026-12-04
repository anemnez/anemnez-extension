//! The forge-neutral contract, `anemnez.forge.v1` (github-extension INIT.md §2a): what any forge answers, so its readers
//! (Horai, Ergon, Substrate scripts) never learn which forge did. Served by github-extension today and by
//! gitlab-extension when it comes; read by Horai first. Its contract seats are D and E, beside M (REVIEW.toml).
//!
//! The protos are text, as anemnez-extension's are (M, on m/69554): a consumer writes them under an include root with
//! [`protos::write_all`], beside [`anemnez_extension`'s own](https://docs.rs/anemnez-extension) (`options.proto`, which
//! every method imports, never copied here), and generates its own stubs. Generated stubs ship here only once two
//! consumers want the same ones, as a feature of this crate, never a second copy (rule 2).
//!
//! Phase 1 is Discovery. PullRequests, Reviews, Checks and Statuses follow as their own reviewed changes.

/// The contract's protos, as text.
pub mod protos {
    pub const DISCOVERY: &str = include_str!("../proto/anemnez/forge/v1/discovery.proto");

    /// Where each proto sits under an include root, as `import` names it.
    pub const FILES: [(&str, &str); 1] = [("anemnez/forge/v1/discovery.proto", DISCOVERY)];

    /// Write every proto under `root`, each only when its bytes differ (so a build script doesn't rebuild itself). Write
    /// anemnez-extension's beside them: `anemnez_extension::protos::write_all(root)`.
    ///
    /// # Errors
    /// The filesystem's.
    pub fn write_all(root: &std::path::Path) -> std::io::Result<()> {
        for (path, text) in FILES {
            let file = root.join(path);
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            if std::fs::read_to_string(&file).ok().as_deref() != Some(text) {
                std::fs::write(&file, text)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
