/// What a person is writing, beside what its product last said is saved (CONTRACT.md
/// a-face-writes-markdown-by-one-editor). Only the editor writes the text, so nothing a face reads or hears can replace words that
/// aren't saved: a newer text from elsewhere is kept beside them, and the person chooses.
public struct MarkdownDraft: Hashable, Sendable {
    /// What a product says of a save.
    public enum Answer: Hashable, Sendable {
        case saved
        /// Not saved: it changed since this draft was opened, to this.
        case changed(String)
        /// Not saved, with why in a person's words.
        case refused(String)
        /// No answer came, so it may have been saved. The next read says.
        case unanswered
    }

    /// One save, given back with its answer, so an answer is only ever its own save's.
    public struct Save: Hashable, Sendable {
        /// The words to save.
        public var text: String { words.text }
        /// What they are a change to: the product saves them only over this.
        public var over: String { base.text }
        fileprivate let words: Exact
        fileprivate let base: Exact
        fileprivate let number: Int
    }

    /// What was known when a read began, given back with what it read.
    public struct Mark: Hashable, Sendable {
        fileprivate let taken: Int
    }

    /// What is in the editor now.
    public var text: String { words.text }
    /// What the product holds, as this draft last knew it: what the words are a change to.
    public var saved: String { held.text }
    /// Someone else's text, come while there were words here not saved.
    public var theirs: String? { other?.text }

    private var words: Exact
    private var held: Exact
    private var other: Exact?
    /// The save on its way.
    var sending: Save? { sent }
    private var sent: Save?
    /// The saves no answer came for: one may land yet, and read back it is these words, never someone else's.
    private var unheard: [Exact] = []
    /// Why the last save isn't known to have landed, until one is.
    private(set) var unsaved: Answer?
    /// How many saves were sent, and how often the product said something new.
    private var saves = 0
    private var taken = 0

    public init(_ saved: String) {
        words = Exact(saved)
        held = words
    }

    /// Whether there are words here the product isn't known to hold.
    public var isChanged: Bool { words != held }
    /// Whether ``save()`` would send: changed, none on its way, and no one else's text to choose against.
    public var canSave: Bool { isChanged && sent == nil && other == nil }

    /// The save to send, judged by the product against what it is over; nil when there is none to send now. Each is owed
    /// one ``answered(_:_:)``, no answer within the face's bound being ``Answer/unanswered``.
    public mutating func save() -> Save? {
        guard canSave else { return nil }
        saves += 1
        sent = Save(words: words, base: held, number: saves)
        unsaved = nil
        return sent
    }

    /// `save`'s answer. One that isn't of the save on its way, since a read already said it landed, says nothing.
    public mutating func answered(_ save: Save, _ answer: Answer) {
        guard save == sent else { return }
        sent = nil
        // A text chosen against since it was sent came after these words, or they couldn't have landed over the one before.
        let chosen = held != save.base
        switch answer {
        case .saved:
            taken += 1
            if chosen { (unsaved, unheard) = (nil, []) } else { landed(save.words) }
        case let .changed(now):
            taken += 1
            // With another text read since, which of the two is newer isn't known: the next read says, and a save is judged
            // over that one.
            if !chosen, other == nil, Exact(now) != held {
                came(Exact(now))
            } else if other == nil, isChanged {
                // There is no one's text to choose against: these words can go again, and weren't saved.
                unsaved = answer
                if !chosen { held = Exact(now) }
            }
        case .refused: unsaved = answer
        case .unanswered: (unsaved, unheard) = (answer, unheard + [save.words])
        }
    }

    /// Taken as a read begins.
    public var mark: Mark { Mark(taken: taken) }

    /// The product's text as it read, by a read begun at `mark`. False where the product said something newer since, so this
    /// may be what it held before: it isn't taken, and the face reads again.
    @discardableResult
    public mutating func read(_ now: String, since mark: Mark) -> Bool {
        guard mark.taken == taken else { return false }
        let now = Exact(now)
        // What it was before a save still on its way, or before someone else's: nothing new.
        guard now != held else {
            held = now
            return true
        }
        taken += 1
        came(now)
        return true
    }

    /// Their text is what these words now change, so a save replaces it.
    mutating func keepMine() {
        guard let other else { return }
        held = other
        self.other = nil
    }

    /// The editor's, of what the person typed, over the words they were shown. Where those aren't the draft's, a newer text
    /// was read and not shown yet, so it is someone else's, and never what these words are a change to.
    mutating func write(_ text: String, over shown: String) {
        let (now, shown) = (Exact(text), Exact(shown))
        if shown != words, now != words {
            other = other ?? words
            held = shown
        }
        words = now
        // Theirs taken, or all that stood against it taken back, as a composition let go is.
        if let other, other == now || (now == held && sent == nil) {
            (words, held, self.other) = (other, other, nil)
        }
    }

    /// The product holds `now`, these words or ones they go on from.
    private mutating func landed(_ now: Exact) {
        let clean = words == now
        held = now
        (unsaved, unheard) = (nil, [])
        // Come after these words were saved, so it replaced them.
        if let other, other != now, clean { (words, held) = (other, other) }
        if clean || other == now { other = nil }
    }

    private mutating func came(_ now: Exact) {
        if now == sent?.words || unheard.contains(now) || now == words {
            // Our own words there: the save landed, whatever its answer says.
            if now == sent?.words { sent = nil }
            other = nil
            landed(now)
        } else if isChanged {
            other = now
            unsaved = nil
        } else {
            (words, held) = (now, now)
        }
    }
}

/// A text the same only byte for byte, but for blank space at its end. To Swift an accent written as one character or as
/// two is one text, and to what stores it they differ. What stores it may drop a blank end, which is no one's change; a
/// blank start can be a code block's.
fileprivate struct Exact: Hashable, Sendable {
    let text: String
    init(_ text: String) { self.text = text }
    private var said: Substring.UnicodeScalarView {
        let all = text.unicodeScalars
        guard let last = all.lastIndex(where: { !$0.properties.isWhitespace }) else { return all[all.endIndex...] }
        return all[...last]
    }
    static func == (a: Exact, b: Exact) -> Bool { a.said.elementsEqual(b.said) }
    func hash(into hasher: inout Hasher) { for scalar in said { hasher.combine(scalar) } }
}
