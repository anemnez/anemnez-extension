#if canImport(AppKit)
import AppKit
import SwiftUI
import Testing

@testable import AnemnezViews

/// The editor in a window no one sees, and the text its face holds.
@MainActor private final class Desk {
    @Observable final class Held { var text: String; init(_ text: String) { self.text = text } }
    private struct Face: View {
        @Bindable var held: Held
        var body: some View { MarkdownEditor(text: $held.text) }
    }
    let held: Held
    let window: NSWindow
    let view: NSTextView

    init(_ text: String) throws {
        held = Held(text)
        let host = NSHostingView(rootView: Face(held: held))
        window = NSWindow(contentRect: NSRect(x: -3000, y: -3000, width: 480, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        func find(_ view: NSView) -> NSTextView? { view as? NSTextView ?? view.subviews.lazy.compactMap(find).first }
        view = try #require(find(host))
        window.makeFirstResponder(view)
    }

    var writer: MarkdownWriter { let writer = MarkdownWriter(); writer.view = view; return writer }
    func settle() { window.contentView?.layoutSubtreeIfNeeded(); RunLoop.main.run(until: Date()) }
}

@MainActor @Suite("A person writes Markdown in the editor", .serialized)
struct MarkdownEditorTests {
    @Test func whatIsWrittenIsTheFacesAndIsUndone() throws {
        let desk = try Desk("plan")
        desk.view.setSelectedRange(NSRange(location: 0, length: 4))
        desk.writer.act(.bold)
        #expect(desk.held.text == "**plan**" && desk.view.selectedRange() == NSRange(location: 2, length: 4))
        desk.view.undoManager?.undo()
        desk.settle()
        #expect(desk.held.text == "plan" && desk.view.string == "plan", "the face hears it, so it isn't put back")
        desk.view.undoManager?.redo()
        desk.settle()
        #expect(desk.held.text == "**plan**" && desk.view.string == "**plan**")
    }

    @Test func returnGoesOnWithAListAndEndsIt() throws {
        let desk = try Desk("- a")
        desk.view.setSelectedRange(NSRange(location: 3, length: 0))
        desk.view.doCommand(by: #selector(NSResponder.insertNewline(_:)))
        #expect(desk.held.text == "- a\n- ")
        desk.view.doCommand(by: #selector(NSResponder.insertNewline(_:)))
        #expect(desk.held.text == "- a\n")
        desk.view.doCommand(by: #selector(NSResponder.insertNewline(_:)))
        #expect(desk.held.text == "- a\n\n", "elsewhere it is only Return")
    }

    /// Quotes and dashes stay as typed, since each is Markdown's.
    @Test func nothingTypedIsCorrected() throws {
        let view = try Desk("").view
        #expect(!view.isAutomaticQuoteSubstitutionEnabled && !view.isAutomaticDashSubstitutionEnabled)
        #expect(!view.isAutomaticTextReplacementEnabled && !view.isRichText)
    }

    /// The face's own new text is shown, the cursor kept within it; one an input method is composing is never cut short.
    @Test func theFacesTextIsShownButNotOverAComposition() throws {
        let desk = try Desk("long words")
        desk.view.setSelectedRange(NSRange(location: 10, length: 0))
        desk.held.text = "new"
        desk.settle()
        #expect(desk.view.string == "new" && desk.view.selectedRange().location == 3)
        desk.view.setMarkedText("に", selectedRange: NSRange(location: 1, length: 0), replacementRange: NSRange(location: 3, length: 0))
        desk.held.text = "theirs"
        desk.settle()
        #expect(desk.view.string == "newに" && desk.view.hasMarkedText())
        desk.writer.act(.bold)
        #expect(desk.view.string == "newに", "no button writes into it either")
    }
}
#endif
