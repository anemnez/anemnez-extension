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
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
