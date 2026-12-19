import Foundation
import Textual

/// Markdown made safe to show, before any view sees it (CONTRACT.md a-face-shows-markdown-by-one-view). What a lane, a
/// peer or a product wrote is data: showing it never calls a host its author chose, since a remote image is a read
/// receipt. So an image becomes words here and leaves no address for the engine to load, and a code block's language
/// is dropped, which would set the engine's JavaScript highlighter on the text.
///
/// No words are lost: raw HTML stays as the characters it is, and a text the parser refuses is shown as
/// written.
struct MarkdownText: MarkupParser {
    func attributedString(for input: String) -> AttributedString { Self.safe(input) }

    nonisolated static func safe(_ input: String) -> AttributedString {
        guard let parsed = try? AttributedString(markdown: input) else { return AttributedString(input) }
        var safe = AttributedString()
        var block: Int?
        for run in parsed.runs {
            let inside = run.presentationIntent?.components ?? []
            let begins = inside.first.map { $0.identity != block } ?? false
            block = inside.first?.identity
            var said = String(parsed[run.range].characters)
            var kept = run.attributes
            if let image = run.imageURL {
                kept.imageURL = nil
                said = unloaded(image, alt: said)
            } else if begins, inside.count > 1, case .listItem = inside[1].kind {
                said = ticked(said)
            }
            kept.presentationIntent = run.presentationIntent.map(withoutLanguage)
            safe.append(AttributedString(said, attributes: kept))
        }
        return safe
    }

    /// A list item's first words with the box they open with drawn: `[ ] a` and `[x] a`, which the parser leaves as they are.
    nonisolated static func ticked(_ said: String) -> String {
        for (written, box) in [("[ ] ", "\u{2610} "), ("[x] ", "\u{2611} "), ("[X] ", "\u{2611} ")] where said.hasPrefix(written) {
            return box + said.dropFirst(written.count)
        }
        return said
    }

    /// What stands for an image: its own words, when it has any, and the host it would have come from.
    nonisolated static func unloaded(_ image: URL, alt: String) -> String {
        // The parser's stand-in for an image with no words of its own.
        let words = alt.replacingOccurrences(of: "\u{FFFC}", with: "").trimmingCharacters(in: .whitespacesAndNewlines)
        let from = image.namedHost.isEmpty ? "image, not loaded" : "image from \(image.namedHost), not loaded"
        return words.isEmpty ? "[\(from)]" : "\(words) [\(from)]"
    }

    /// `intent` with no code block naming its language, nested as it was.
    nonisolated static func withoutLanguage(_ intent: PresentationIntent) -> PresentationIntent {
        // `components` is innermost first, and each is built on its parent.
        var built: PresentationIntent?
        for component in intent.components.reversed() {
            var kind = component.kind
            if case .codeBlock = kind { kind = .codeBlock(languageHint: nil) }
            built = PresentationIntent(kind, identity: component.identity, parent: built)
        }
        return built ?? intent
    }
}
