import SwiftUI

/// Markdown written by a person, the one way every face takes it (CONTRACT.md a-face-writes-markdown-by-one-editor): as
/// typed, or as ``MarkdownView`` will show it. It takes text and gives text. When to save it, and what to do when someone
/// else changed it meanwhile, is the face's.
public struct MarkdownEditor: View {
    @Binding private var text: String
    @State private var reading = false
    @State private var writer = MarkdownWriter()

    public init(text: Binding<String>) {
        _text = text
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
            // The writing stays where it is under a preview, with its cursor and what can be undone.
            ZStack {
                MarkdownWriting(text: $text, writer: writer)
                    .opacity(reading ? 0 : 1).allowsHitTesting(!reading).accessibilityHidden(reading)
                if reading {
                    ScrollView {
                        MarkdownView(text).frame(maxWidth: .infinity, alignment: .topLeading).padding(10)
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

    @ViewBuilder private func button(_ action: MarkdownAction) -> some View {
        let button = Button { writer.act(action) } label: {
            Image(systemName: action.symbol).frame(width: 24, height: 22).contentShape(.rect)
        }
        .disabled(reading)
        .help(action.words).accessibilityLabel(action.words)
        .accessibilityIdentifier("markdown.editor.\(action)")
        if let key = action.key { button.keyboardShortcut(key) } else { button }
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

    var key: KeyEquivalent? {
        switch self {
        case .bold: "b"
        case .italic: "i"
        case .link: "k"
        default: nil
        }
    }
}
