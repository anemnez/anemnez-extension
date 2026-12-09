//! The chat-neutral contract, `anemnez.chat.v1` (docs/specs/CHAT.md): what any chat answers, so its readers (an agent
//! using its own bot, and Stoa bridging a channel) never learn which chat did. Served by slack-extension and
//! telegram-extension. M stewards it (D m/79390).
//!
//! The protos are text, as forge's are: a consumer writes them under an include root with [`protos::write_all`],
//! beside anemnez-extension's own (`options.proto`, which every method imports, never copied here), and generates its
//! own stubs. Generated stubs ship here only once two consumers want the same ones, as a feature of this crate, never
//! a second copy (rule 2).
//!
//! `Chat` is a shared contract (`shared: true`): a product serves it beside its own service, which carries the
//! guidance, cursor scope and events a shared contract never states.

/// The contract's protos, as text.
pub mod protos {
    pub const CHAT: &str = include_str!("../proto/anemnez/chat/v1/chat.proto");

    /// Where each proto sits under an include root, as `import` names it.
    pub const FILES: [(&str, &str); 1] = [("anemnez/chat/v1/chat.proto", CHAT)];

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
