import SwiftUI
import Textual

/// Markdown shown to a person, the one way every face shows it (CONTRACT.md a-face-shows-markdown-by-one-view). It loads
/// nothing, and opens a link only once they say so. The engine is this target's own: no type of it is in this API.
public struct MarkdownView: View {
    private let text: String
    @State private var asked: LinkQuestion?
    /// The face's own way to open a link, which a yes goes on to.
    @Environment(\.openURL) private var open

    public init(_ text: String) {
        self.text = text
    }

    public var body: some View {
        StructuredText(text, parser: MarkdownText())
            .textual.headingStyle(QuietHeading())
            .textual.textSelection(.enabled)
            .accessibilityIdentifier("markdown.text")
            .environment(\.openURL, OpenURLAction { url in
                asked = LinkQuestion(url)
                return .handled
            })
            .alert(asked?.title ?? "", isPresented: asking, presenting: asked) { question in
                if question.opens {
                    Button("Open") { open(question.url) }
                        .accessibilityIdentifier("markdown.link.open")
                    Button("Cancel", role: .cancel) {}
                        .accessibilityIdentifier("markdown.link.cancel")
                } else {
                    Button("OK", role: .cancel) {}
                        .accessibilityIdentifier("markdown.link.refused")
                }
            } message: { question in
                Text(verbatim: question.detail)
            }
    }

    private var asking: Binding<Bool> {
        Binding(get: { asked != nil }, set: { if !$0 { asked = nil } })
    }
}

/// Headings a little above the text: these are notes inside a panel, never a page of their own.
private struct QuietHeading: StructuredText.HeadingStyle {
    private static let scales: [CGFloat] = [1.4, 1.25, 1.1]

    func makeBody(configuration: Configuration) -> some View {
        let level = configuration.headingLevel
        configuration.label
            .textual.fontScale(Self.scales.indices.contains(level - 1) ? Self.scales[level - 1] : 1)
            .textual.blockSpacing(.fontScaled(top: 1, bottom: 0.4))
            .fontWeight(.semibold)
    }
}
