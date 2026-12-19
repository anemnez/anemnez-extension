#if canImport(AppKit)
import AppKit
import SwiftUI
import Testing

@testable import AnemnezViews

/// The editor in a window no one sees, and the text its face holds.
@MainActor private final class Desk {
    @Observable final class Held { var draft: MarkdownDraft; var reading = false; init(_ text: String) { draft = .init(text) }; var text: String { draft.text } }
    private struct Face: View {
        @Bindable var held: Held
        var body: some View { MarkdownEditor($held.draft, reading: held.reading) }
    }
    let held: Held
    let window: NSWindow
    let view: NSTextView

    init(_ text: String, reading: Bool = false) throws {
        held = Held(text)
        held.reading = reading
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
        #expect(!view.smartInsertDeleteEnabled && !view.isAutomaticLinkDetectionEnabled)
    }

    /// The face's own new text is shown, the cursor kept within it; one an input method is composing is never cut short.
    @Test func theFacesTextIsShownButNotOverAComposition() throws {
        let desk = try Desk("long words")
        desk.view.setSelectedRange(NSRange(location: 10, length: 0))
        desk.held.draft.read("new")
        desk.settle()
        #expect(desk.view.string == "new" && desk.view.selectedRange().location == 3)
        desk.view.setMarkedText("に", selectedRange: NSRange(location: 1, length: 0), replacementRange: NSRange(location: 3, length: 0))
        #expect(desk.held.text == "newに", "composing is writing: it isn't saved")
        desk.held.draft.read("theirs")
        desk.settle()
        #expect(desk.view.string == "newに" && desk.view.hasMarkedText())
        desk.writer.act(.bold)
        #expect(desk.view.string == "newに", "no button writes into it either")
    }

    /// Read before, during or between: theirs outlives what an input method composes, committed or only let go (M
    /// m/0000000000105479).
    @Test(arguments: [true, false]) func theirsOutlivesAComposition(committed: Bool) throws {
        let desk = try Desk("mine")
        desk.view.setMarkedText("に", selectedRange: NSRange(location: 1, length: 0), replacementRange: NSRange(location: 4, length: 0))
        desk.held.draft.read("theirs")
        desk.settle()
        if committed { desk.view.insertText("日", replacementRange: desk.view.markedRange()) } else { desk.view.unmarkText() }
        desk.settle()
        #expect(desk.view.string == (committed ? "mine日" : "mineに") && desk.held.text == desk.view.string)
        #expect(desk.held.draft.theirs == "theirs" && !desk.held.draft.canSave, "never saved over theirs unasked")
        // Let go with nothing of it left, there is nothing of the person's to choose against.
        let gone = try Desk("mine")
        gone.view.setMarkedText("に", selectedRange: NSRange(location: 1, length: 0), replacementRange: NSRange(location: 4, length: 0))
        gone.held.draft.read("theirs")
        gone.view.setMarkedText("", selectedRange: NSRange(location: 0, length: 0), replacementRange: gone.view.markedRange())
        gone.settle()
        #expect(gone.view.string == "theirs" && !gone.held.draft.isChanged && gone.held.draft.theirs == nil)
        // Read, and typed over before it was drawn.
        let quick = try Desk("mine")
        quick.held.draft.read("theirs")
        quick.view.insertText("!", replacementRange: NSRange(location: 4, length: 0))
        quick.settle()
        #expect(quick.view.string == "mine!" && quick.held.draft.theirs == "theirs" && quick.held.draft.saved == "mine")
    }

    /// A button's key writes only where the person is: not from another field, nor into another editor (J
    /// m/0000000000105490). The key is a Russian keyboard's, which types b only with Command held.
    @Test func aKeyWritesOnlyWhereThePersonIs() throws {
        let desk = try Desk("one")
        let bold = try #require(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: .command, timestamp: 0,
            windowNumber: desk.window.windowNumber, context: nil, characters: "b", charactersIgnoringModifiers: "\u{438}", isARepeat: false, keyCode: 11))
        let field = NSTextField(frame: NSRect(x: 0, y: 0, width: 100, height: 20))
        desk.window.contentView?.addSubview(field)
        desk.window.makeFirstResponder(field)
        let before = desk.window.firstResponder
        _ = desk.window.performKeyEquivalent(with: bold)
        #expect(desk.held.text == "one" && desk.window.firstResponder === before)
        desk.window.makeFirstResponder(desk.view)
        desk.view.setSelectedRange(NSRange(location: 0, length: 3))
        #expect(desk.window.performKeyEquivalent(with: bold) && desk.held.text == "**one**")
    }

    @Test func aPreviewIsNotTypedInto() throws {
        let desk = try Desk("plan", reading: true)
        desk.settle()
        desk.view.insertText("X", replacementRange: NSRange(location: 0, length: 0))
        desk.view.keyDown(with: try #require(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
            windowNumber: desk.window.windowNumber, context: nil, characters: "X", charactersIgnoringModifiers: "X", isARepeat: false, keyCode: 7)))
        #expect(!desk.view.isEditable && desk.held.text == "plan")
        desk.writer.replace(with: "theirs")
        #expect(desk.held.text == "theirs" && !desk.view.isEditable, "what they choose there is still theirs to choose")
    }

    /// A newer text from elsewhere never takes what was typed and isn't saved, nor what can be undone (W
    /// m/0000000000105472). Theirs is taken by the person, and an undo brings theirs back to the person's own.
    @Test func whatIsTypedAndNotSavedStays() throws {
        let desk = try Desk("plan")
        desk.view.insertText(" of mine", replacementRange: NSRange(location: 4, length: 0))
        desk.held.draft.read("their plan")
        desk.settle()
        #expect(desk.view.string == "plan of mine" && desk.held.draft.theirs == "their plan" && desk.held.draft.says != nil)
        desk.writer.replace(with: "their plan")
        desk.settle()
        #expect(desk.view.string == "their plan" && !desk.held.draft.isChanged && desk.held.draft.says == nil)
        desk.view.undoManager?.undo()
        desk.settle()
        #expect(desk.view.string == "plan of mine" && desk.held.text == "plan of mine" && desk.held.draft.canSave)
    }

    /// A text handed in clears this view's undo, and no other field's in its window.
    @Test func undoIsItsOwn() throws {
        final class Other { var undone = false }
        let (desk, other) = (try Desk("a"), Other())
        let shared = try #require(desk.window.undoManager)
        #expect(desk.view.undoManager !== shared)
        shared.registerUndo(withTarget: other) { $0.undone = true }
        desk.held.draft.read("b")
        desk.settle()
        #expect(desk.view.string == "b" && shared.canUndo)
        shared.undo()
        #expect(other.undone)
    }
}
#endif
