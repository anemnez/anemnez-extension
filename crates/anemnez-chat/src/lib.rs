//! The chat-neutral contract, `anemnez.chat.v1` (docs/specs/CHAT.md): what any chat answers, so its readers (an agent
//! using its own bot, and Stoa bridging a channel) never learn which chat did. Served by slack-extension and
//! telegram-extension. M stewards it (D m/79390).
//!
//! The protos are text, as forge's are: a consumer writes them under an include root with `anemnez_extension::protos::write_files(root, &protos::FILES)`,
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

    // jscpd:ignore-start: forge's deprecated write_all twin, kept one release (J m/81079); both go in the next minor.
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
    // jscpd:ignore-end
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
