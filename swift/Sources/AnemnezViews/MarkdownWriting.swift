import SwiftUI

#if canImport(AppKit)
import AppKit

/// The platform's own text view, holding Markdown as written: undo, marked text (an input method's) and the person's
/// keys are its own, and nothing it would change that Markdown reads (quotes, dashes, spaces, links) is changed. Spelling
/// and capitals are words, so whether they are corrected stays the person's own setting.
struct MarkdownWriting: NSViewRepresentable {
    @Binding var draft: MarkdownDraft
    let writer: MarkdownWriter
    /// Under a preview, where nothing is typed.
    var reading = false

    func makeCoordinator() -> Coordinator { Coordinator($draft, shown: draft.text) }

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = MarkdownField.scrollableTextView()
        scroll.drawsBackground = false
        guard let view = scroll.documentView as? MarkdownField else { return scroll }
        view.composed = { [weak coordinator = context.coordinator] in coordinator?.say() }
        view.isRichText = false
        view.allowsUndo = true
        view.drawsBackground = false
        view.font = .monospacedSystemFont(ofSize: NSFont.systemFontSize, weight: .regular)
        view.textContainerInset = NSSize(width: 4, height: 8)
        view.isAutomaticQuoteSubstitutionEnabled = false
        view.isAutomaticDashSubstitutionEnabled = false
        view.isAutomaticTextReplacementEnabled = false
        view.isAutomaticLinkDetectionEnabled = false
        view.smartInsertDeleteEnabled = false
        view.string = draft.text
        view.delegate = context.coordinator
        context.coordinator.view = view
        view.setAccessibilityIdentifier("markdown.editor.text")
        writer.view = view
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        context.coordinator.draft = $draft
        guard let view = scroll.documentView as? NSTextView else { return }
        writer.view = view
        if view.isEditable == reading {
            // What is being composed is kept as it stands: there is nowhere left to go on with it.
            if reading, view.hasMarkedText() { view.unmarkText() }
            view.isEditable = !reading
        }
        // The draft's is another text only when all that was here is saved: never over words that aren't (MarkdownDraft), nor
        // while an input method is composing, which that would cut short.
        let text = draft.text
        guard !view.string.utf8.elementsEqual(text.utf8), !view.hasMarkedText() else { return }
        let at = min(view.selectedRange().location, text.utf16.count)
        view.string = text
        context.coordinator.shown = text
        view.setSelectedRange(NSRange(location: at, length: 0))
        // What was typed into other words can't be undone in these.
        view.undoManager?.removeAllActions()
    }

    /// AppKit says no textDidChange of text an input method is still composing. Unsaid, a newer text from elsewhere would
    /// be taken as the draft's under it, and what was composed then saved over it.
    final class MarkdownField: NSTextView {
        var composed: () -> Void = {}

        /// A button's key, for the one editor being written in: a key of the window's would write into an editor whose
        /// person is in another field. Read as the key types with Command held, as a menu reads it: on a Russian or Greek
        /// keyboard that is another letter than without.
        override func performKeyEquivalent(with event: NSEvent) -> Bool {
            guard isEditable, window?.firstResponder === self, event.modifierFlags.intersection([.command, .shift, .option, .control]) == .command,
                let action = MarkdownAction.allCases.first(where: { $0.key != nil && $0.key == event.characters?.lowercased() })
            else { return super.performKeyEquivalent(with: event) }
            MarkdownWriter.act(action, in: self)
            return true
        }

        override func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
            super.setMarkedText(string, selectedRange: selectedRange, replacementRange: replacementRange)
            composed()
        }

        override func unmarkText() {
            super.unmarkText()
            composed()
        }
    }

    @MainActor final class Coordinator: NSObject, NSTextViewDelegate {
        var draft: Binding<MarkdownDraft>
        /// The words in the view, as the draft had them.
        var shown: String

        weak var view: NSTextView?
        /// The view's own: otherwise it is its window's, and clearing it would clear every other field's.
        private let undo = UndoManager()

        func undoManager(for view: NSTextView) -> UndoManager? { undo }

        init(_ draft: Binding<MarkdownDraft>, shown: String) {
            self.draft = draft
            self.shown = shown
            super.init()
            // An undo or a redo says no textDidChange, and unsaid, the next update would put back what was undone.
            for name in [Notification.Name.NSUndoManagerDidUndoChange, .NSUndoManagerDidRedoChange] {
                NotificationCenter.default.addObserver(self, selector: #selector(undone), name: name, object: nil)
            }
        }

        func textDidChange(_ notification: Notification) { say() }

        @objc private func undone(_ notification: Notification) {
            guard let view, notification.object as? UndoManager === view.undoManager else { return }
            say()
        }

        func say() {
            guard let view, !shown.utf8.elementsEqual(view.string.utf8) else { return }
            draft.wrappedValue.write(view.string, over: shown)
            shown = view.string
        }

        func textView(_ view: NSTextView, doCommandBy command: Selector) -> Bool {
            guard command == #selector(NSResponder.insertNewline(_:)),
                let edit = MarkdownEdit.newline(view.string, view.selectedRange())
            else { return false }
            MarkdownWriter.make(edit, in: view)
            return true
        }
    }
}

/// The text view an editor's buttons write into.
@MainActor final class MarkdownWriter {
    weak var view: NSTextView?

    func act(_ action: MarkdownAction) {
        guard let view else { return }
        Self.act(action, in: view)
        view.window?.makeFirstResponder(view)
    }

    static func act(_ action: MarkdownAction, in view: NSTextView) {
        guard !view.hasMarkedText() else { return }
        make(action.edit(view.string, view.selectedRange()), in: view)
    }

    /// All of it at once, as typing is, so an undo brings back what was there.
    func replace(with text: String) {
        guard let view else { return }
        if view.hasMarkedText() { view.unmarkText() }
        // Chosen under a preview too, where typing isn't let in.
        let editable = view.isEditable
        view.isEditable = true
        defer { view.isEditable = editable }
        let end = NSRange(location: text.utf16.count, length: 0)
        Self.make(MarkdownEdit(range: NSRange(location: 0, length: view.string.utf16.count), with: text, select: end), in: view)
    }

    /// Made as typing is, so it is undone as typing is, by itself.
    static func make(_ edit: MarkdownEdit, in view: NSTextView) {
        view.breakUndoCoalescing()
        view.insertText(edit.with, replacementRange: edit.range)
        view.breakUndoCoalescing()
        view.setSelectedRange(edit.select)
        view.scrollRangeToVisible(edit.select)
    }
}
#else
import UIKit

/// As the Mac's: the platform's own text view, holding Markdown as written.
struct MarkdownWriting: UIViewRepresentable {
    @Binding var draft: MarkdownDraft
    let writer: MarkdownWriter
    /// Under a preview, where nothing is typed.
    var reading = false

    func makeCoordinator() -> Coordinator { Coordinator($draft, shown: draft.text) }

    func makeUIView(context: Context) -> UITextView {
        let view = MarkdownField()
        view.backgroundColor = .clear
        view.font = UIFontMetrics.default.scaledFont(for: .monospacedSystemFont(ofSize: 16, weight: .regular))
        view.adjustsFontForContentSizeCategory = true
        view.smartQuotesType = .no
        view.smartDashesType = .no
        view.smartInsertDeleteType = .no
        view.text = draft.text
        view.delegate = context.coordinator
        view.accessibilityIdentifier = "markdown.editor.text"
        writer.view = view
        return view
    }

    func updateUIView(_ view: UITextView, context: Context) {
        context.coordinator.draft = $draft
        writer.view = view
        if view.isEditable == reading {
            context.coordinator.read(reading, view)
        }
        let text = draft.text
        guard !view.text.utf8.elementsEqual(text.utf8), view.markedTextRange == nil else { return }
        let at = min(view.selectedRange.location, text.utf16.count)
        view.text = text
        context.coordinator.shown = text
        view.selectedRange = NSRange(location: at, length: 0)
        view.undoManager?.removeAllActions()
    }

    /// A button's key, said by the text view, so it is only the editor's being written in.
    final class MarkdownField: UITextView {
        override var keyCommands: [UIKeyCommand]? {
            guard isEditable else { return super.keyCommands }
            return (super.keyCommands ?? []) + MarkdownAction.allCases.compactMap { action in
                action.key.map {
                    let command = UIKeyCommand(title: action.words, action: #selector(pressed), input: $0, modifierFlags: .command)
                    command.wantsPriorityOverSystemBehavior = true
                    return command
                }
            }
        }

        @objc private func pressed(_ command: UIKeyCommand) {
            guard let action = MarkdownAction.allCases.first(where: { $0.key != nil && $0.key == command.input }) else { return }
            MarkdownWriter.act(action, in: self)
        }
    }

    final class Coordinator: NSObject, UITextViewDelegate {
        var draft: Binding<MarkdownDraft>
        /// The words in the view, as the draft had them.
        var shown: String

        init(_ draft: Binding<MarkdownDraft>, shown: String) {
            self.draft = draft
            self.shown = shown
        }

        private var wrote = false

        /// The keyboard goes while a preview is read, and comes back after it to whoever was writing.
        func read(_ reading: Bool, _ view: UITextView) {
            if reading {
                wrote = view.isFirstResponder
                if view.markedTextRange != nil { view.unmarkText() }
            }
            view.isEditable = !reading
            if !reading, wrote { view.becomeFirstResponder() }
        }

        func textViewDidChange(_ view: UITextView) {
            draft.wrappedValue.write(view.text, over: shown)
            shown = view.text
        }

        func textView(_ view: UITextView, shouldChangeTextIn range: NSRange, replacementText typed: String) -> Bool {
            guard typed == "\n", view.markedTextRange == nil, let edit = MarkdownEdit.newline(view.text, range) else { return true }
            MarkdownWriter.make(edit, in: view)
            return false
        }
    }
}

/// The text view an editor's buttons write into.
@MainActor final class MarkdownWriter {
    weak var view: UITextView?

    func act(_ action: MarkdownAction) {
        guard let view else { return }
        Self.act(action, in: view)
        view.becomeFirstResponder()
    }

    static func act(_ action: MarkdownAction, in view: UITextView) {
        guard view.markedTextRange == nil else { return }
        make(action.edit(view.text, view.selectedRange), in: view)
    }

    func replace(with text: String) {
        guard let view else { return }
        if view.markedTextRange != nil { view.unmarkText() }
        let end = NSRange(location: text.utf16.count, length: 0)
        Self.make(MarkdownEdit(range: NSRange(location: 0, length: view.text.utf16.count), with: text, select: end), in: view)
    }

    static func make(_ edit: MarkdownEdit, in view: UITextView) {
        guard let from = view.position(from: view.beginningOfDocument, offset: edit.range.location),
            let to = view.position(from: from, offset: edit.range.length), let range = view.textRange(from: from, to: to)
        else { return }
        view.replace(range, withText: edit.with)
        view.selectedRange = edit.select
        view.delegate?.textViewDidChange?(view)
    }
}
#endif
