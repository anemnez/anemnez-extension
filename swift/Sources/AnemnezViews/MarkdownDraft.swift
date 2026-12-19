/// What a person is writing, beside what its product last said is saved (CONTRACT.md
/// a-face-writes-markdown-by-one-editor). Only the editor writes the text, so nothing a face reads or hears can replace words that
/// aren't saved: a newer text from elsewhere is kept beside them, and the person chooses.
public struct MarkdownDraft: Equatable, Sendable {
    /// What a product says of a save.
    public enum Answer: Equatable, Sendable {
        case saved
        /// Not saved: it changed since this draft was opened, to this.
        case changed(String)
        /// Not saved, with why in a person's words.
        case refused(String)
        /// No answer came, so it may have been saved. The next read says.
        case unanswered
    }

    /// What is in the editor now.
    public private(set) var text: String
    /// What the product holds, as this draft last knew it: what the words are a change to.
    public private(set) var saved: String
    /// A save on its way, as it was sent.
    private(set) var sent: String?
    /// The last save no answer came for: it may land yet, and read back it is these words, never someone else's.
    private(set) var unheard: String?
    /// Someone else's text, come while there were words here not saved.
    public private(set) var theirs: String?
    /// Why the last save isn't known to have landed, until one is.
    private(set) var unsaved: Answer?

    public init(_ saved: String) {
        text = saved
        self.saved = saved
    }

    /// Whether there are words here the product isn't known to hold.
    public var isChanged: Bool { text != saved }
    /// Whether ``save()`` would send: changed, none on its way, and no one else's text to choose against.
    public var canSave: Bool { isChanged && sent == nil && theirs == nil }

    /// The text to save, judged by the product against ``saved``; nil when there is none to send now. Each is owed one
    /// ``answered(_:)``, no answer within the face's bound being ``Answer/unanswered``.
    public mutating func save() -> String? {
        guard canSave else { return nil }
        sent = text
        unsaved = nil
        return text
    }

    public mutating func answered(_ answer: Answer) {
        guard let sent else { return }
        self.sent = nil
        switch answer {
        case .saved: landed(sent)
        case let .changed(now): read(now)
        case .refused: unsaved = answer
        case .unanswered: (unsaved, unheard) = (answer, sent)
        }
    }

    /// The product's text as it now reads.
    public mutating func read(_ now: String) {
        if now == sent || now == unheard {
            // Our own words there: the save landed, whatever its answer says.
            if now == sent { sent = nil }
            theirs = nil
            return landed(now)
        }
        // What it was before a save still on its way, or before someone else's: nothing new.
        if now != saved { came(now) }
    }

    /// Their text is what these words now change, so a save replaces it.
    mutating func keepMine() {
        guard let theirs else { return }
        saved = theirs
        self.theirs = nil
    }

    /// The editor's, of what the person typed, over the words they were shown. Where those aren't the draft's, a newer text
    /// was read and not shown yet, so it is someone else's, and never what these words are a change to.
    mutating func write(_ text: String, over shown: String) {
        if shown != self.text, text != self.text {
            theirs = theirs ?? self.text
            saved = shown
        }
        self.text = text
        // Theirs taken, or all that stood against it taken back, as a composition let go is.
        if let theirs, theirs == text || (text == saved && sent == nil) {
            (self.text, saved, self.theirs) = (theirs, theirs, nil)
        }
    }

    private mutating func landed(_ now: String) {
        let clean = text == now
        saved = now
        (unsaved, unheard) = (nil, nil)
        // Come after these words were saved, so it replaced them.
        if let theirs, theirs != now, clean {
            text = theirs
            saved = theirs
        }
        if clean || theirs == now { theirs = nil }
    }

    private mutating func came(_ now: String) {
        if text == now {
            theirs = nil
            landed(now)
        } else if isChanged {
            theirs = now
            unsaved = nil
        } else {
            text = now
            saved = now
        }
    }
}
