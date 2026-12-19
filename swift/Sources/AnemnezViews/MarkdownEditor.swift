import SwiftUI

/// Markdown written by a person, the one way every face takes it (CONTRACT.md a-face-writes-markdown-by-one-editor): as
/// typed, or as ``MarkdownView`` will show it. When to save the draft, and within what bound, is the face's; the editor
/// keeps the person's words through it, and says when they aren't saved.
public struct MarkdownEditor: View {
    @Binding private var draft: MarkdownDraft
    @State private var reading: Bool
    @State private var writer = MarkdownWriter()

    public init(_ draft: Binding<MarkdownDraft>) {
        self.init(draft, reading: false)
    }

    init(_ draft: Binding<MarkdownDraft>, reading: Bool) {
        _draft = draft
        _reading = State(initialValue: reading)
    }

    public var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 2) {
                ForEach(MarkdownAction.allCases, id: \.self) { action in
                    button(action)
                }
                Spacer(minLength: 8)
                Picker("Show", selection: $reading) {
                    Text("Write").tag(false)
                    Text("Preview").tag(true)
                }
                .pickerStyle(.segmented).labelsHidden().fixedSize()
                .accessibilityIdentifier("markdown.editor.show")
            }
            .buttonStyle(.borderless)
            .padding(6)
            Divider()
            if let said = draft.says {
                HStack(spacing: 8) {
                    Label(said, systemImage: "exclamationmark.circle").frame(maxWidth: .infinity, alignment: .leading)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("markdown.editor.unsaved")
                    if let theirs = draft.theirs {
                        Button("Use Theirs") { writer.replace(with: theirs) }
                            .help("Undo brings yours back").accessibilityIdentifier("markdown.editor.theirs")
                        Button("Keep Mine") { draft.keepMine() }
                            .help("Saving will replace theirs").accessibilityIdentifier("markdown.editor.mine")
                    }
                }
                .font(.callout).padding(8)
                Divider()
            }
            // The writing stays where it is under a preview, with its cursor and what can be undone.
            ZStack {
                MarkdownWriting(draft: $draft, writer: writer, reading: reading)
                    .opacity(reading ? 0 : 1).allowsHitTesting(!reading).accessibilityHidden(reading)
                if reading {
                    ScrollView {
                        MarkdownView(draft.text).frame(maxWidth: .infinity, alignment: .topLeading).padding(10)
                    }
                }
            }
        }
        .background(.background, in: .rect(cornerRadius: 8))
        .clipShape(.rect(cornerRadius: 8))
        .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(.separator) }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("markdown.editor")
    }

    private func button(_ action: MarkdownAction) -> some View {
        Button { writer.act(action) } label: {
            Image(systemName: action.symbol).frame(width: 24, height: 22).contentShape(.rect)
        }
        .disabled(reading)
        .help(action.words + (action.key.map { " (⌘\($0.uppercased()))" } ?? "")).accessibilityLabel(action.words)
        .accessibilityIdentifier("markdown.editor.\(action)")
    }
}

extension MarkdownDraft {
    /// Why the words here aren't saved, for the person who wrote them; nil when there is nothing to say.
    var says: String? {
        if theirs != nil { return "Someone else changed this while you were writing. Your words are still here, not saved." }
        // Undone back to what is saved, there is nothing to save and so nothing to say.
        guard isChanged else { return nil }
        return switch unsaved {
        case let .refused(why): "This wasn't saved. \(why)"
        case .unanswered: "It isn't clear whether this was saved. Your words are still here."
        case .changed: "This wasn't saved. Your words are still here, and you can save them again."
        case .saved, nil: nil
        }
    }
}

extension MarkdownAction {
    var words: String {
        switch self {
        case .bold: "Bold"
        case .italic: "Italic"
        case .code: "Code"
        case .link: "Link"
        case .heading: "Heading"
        case .bullets: "Bulleted list"
        case .numbers: "Numbered list"
        case .boxes: "Checklist"
        }
    }

    var symbol: String {
        switch self {
        case .bold: "bold"
        case .italic: "italic"
        case .code: "chevron.left.forwardslash.chevron.right"
        case .link: "link"
        case .heading: "number"
        case .bullets: "list.bullet"
        case .numbers: "list.number"
        case .boxes: "checklist"
        }
    }

    /// Its key with Command, heard by the text view being written in (MarkdownField).
    var key: String? {
        switch self {
        case .bold: "b"
        case .italic: "i"
        case .link: "k"
        default: nil
        }
    }
}
