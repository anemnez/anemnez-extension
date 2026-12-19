import SwiftUI

#if canImport(AppKit)
import AppKit

/// The platform's own text view, holding Markdown as written: undo, marked text (an input method's) and the person's
/// keys are its own, and nothing it would correct (quotes, dashes) is, since each is Markdown's.
struct MarkdownWriting: NSViewRepresentable {
    @Binding var text: String
    let writer: MarkdownWriter

    func makeCoordinator() -> Coordinator { Coordinator($text) }

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSTextView.scrollableTextView()
        scroll.drawsBackground = false
        guard let view = scroll.documentView as? NSTextView else { return scroll }
        view.isRichText = false
        view.allowsUndo = true
        view.drawsBackground = false
        view.font = .monospacedSystemFont(ofSize: NSFont.systemFontSize, weight: .regular)
        view.textContainerInset = NSSize(width: 4, height: 8)
        view.isAutomaticQuoteSubstitutionEnabled = false
        view.isAutomaticDashSubstitutionEnabled = false
        view.isAutomaticTextReplacementEnabled = false
        view.isAutomaticLinkDetectionEnabled = false
        view.string = text
        view.delegate = context.coordinator
        context.coordinator.view = view
        view.setAccessibilityIdentifier("markdown.editor.text")
        writer.view = view
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        context.coordinator.text = $text
        guard let view = scroll.documentView as? NSTextView else { return }
        writer.view = view
        // Only what its face put there: never while an input method is composing, which that would cut short.
        guard view.string != text, !view.hasMarkedText() else { return }
        let at = min(view.selectedRange().location, text.utf16.count)
        view.string = text
        view.setSelectedRange(NSRange(location: at, length: 0))
        // What was typed into other words can't be undone in these.
        view.undoManager?.removeAllActions()
    }

    final class Coordinator: NSObject, NSTextViewDelegate {
        var text: Binding<String>

        weak var view: NSTextView?

        init(_ text: Binding<String>) {
            self.text = text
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

        private func say() {
            guard let view, text.wrappedValue != view.string else { return }
            text.wrappedValue = view.string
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
        guard let view, !view.hasMarkedText() else { return }
        Self.make(action.edit(view.string, view.selectedRange()), in: view)
        view.window?.makeFirstResponder(view)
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
    @Binding var text: String
    let writer: MarkdownWriter

    func makeCoordinator() -> Coordinator { Coordinator($text) }

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        view.backgroundColor = .clear
        view.font = UIFontMetrics.default.scaledFont(for: .monospacedSystemFont(ofSize: 16, weight: .regular))
        view.adjustsFontForContentSizeCategory = true
        view.smartQuotesType = .no
        view.smartDashesType = .no
        view.text = text
        view.delegate = context.coordinator
        view.accessibilityIdentifier = "markdown.editor.text"
        writer.view = view
        return view
    }

    func updateUIView(_ view: UITextView, context: Context) {
        context.coordinator.text = $text
        writer.view = view
        guard view.text != text, view.markedTextRange == nil else { return }
        let at = min(view.selectedRange.location, text.utf16.count)
        view.text = text
        view.selectedRange = NSRange(location: at, length: 0)
        view.undoManager?.removeAllActions()
    }

    final class Coordinator: NSObject, UITextViewDelegate {
        var text: Binding<String>

        init(_ text: Binding<String>) { self.text = text }

        func textViewDidChange(_ view: UITextView) { text.wrappedValue = view.text }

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
        guard let view, view.markedTextRange == nil else { return }
        Self.make(action.edit(view.text, view.selectedRange), in: view)
        view.becomeFirstResponder()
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
