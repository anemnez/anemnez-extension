import Testing

@testable import AnemnezViews

/// Every order a person, their face, the product and someone else can act in, within the few acts `Desk` allows.
@Suite("No order of saves, reads and other people's changes loses a person's words")
struct MarkdownDraftWalk {
    /// The product as it stands, which drops a blank end as it stores, and what is between it and the draft.
    private struct Desk: Hashable {
        struct Reading: Hashable {
            let text: String
            let mark: MarkdownDraft.Mark
        }

        struct Saving: Hashable {
            let save: MarkdownDraft.Save
            var answer: MarkdownDraft.Answer?
            var gaveUp = false
        }

        var draft = MarkdownDraft("old")
        var product = "old"
        /// Every text the product held since the person last chose to keep theirs.
        var kept: Set<String> = ["old"]
        var saves: [Saving] = []
        var reads: [Reading] = []
        var (typed, others, begun, sent, chosen) = (0, 0, 0, 0, 0)
        var astray = false

        mutating func hold(_ text: String) {
            product = Self.stored(text)
            kept.insert(product)
        }

        static func stored(_ text: String) -> String {
            String(text.reversed().drop(while: \.isWhitespace).reversed())
        }

        /// Whether the product held the words on screen since the person last chose.
        var held: Bool { kept.contains(Self.stored(draft.text)) }

        /// Every desk one act from this one, and whether the act was the person's own on the words.
        func next() -> [(String, Desk, Bool)] {
            var all: [(String, Desk, Bool)] = []
            func act(_ name: String, own: Bool = false, _ change: (inout Desk) -> Void) {
                var desk = self
                change(&desk)
                all.append((name, desk, own))
            }
            if typed < 2 {
                act("type", own: true) { $0.typed += 1; $0.draft.write("mine \($0.typed)\n", over: $0.draft.text) }
            }
            if others < 2 { act("another's change") { $0.others += 1; $0.hold("theirs \($0.others)") } }
            if begun < 2 { act("read begins") { $0.begun += 1; $0.reads.append(.init(text: $0.product, mark: $0.draft.mark)) } }
            if sent < 2, draft.canSave { act("save") { $0.sent += 1; $0.saves.append(.init(save: $0.draft.save()!)) } }
            if draft.theirs != nil, chosen < 1 {
                act("keep mine", own: true) { $0.chosen += 1; $0.draft.keepMine(); $0.kept = [] }
            }
            for at in reads.indices {
                act("read \(at) answers") { desk in
                    let read = desk.reads.remove(at: at)
                    // Taken, it is what the next save is over, to the byte.
                    if desk.draft.read(read.text, since: read.mark), desk.draft.theirs == nil {
                        desk.astray = desk.astray || !desk.draft.saved.utf8.elementsEqual(read.text.utf8)
                    }
                }
            }
            for (at, saving) in saves.enumerated() {
                if let answer = saving.answer {
                    act("save \(at) answered") { $0.saves.remove(at: at); $0.draft.answered(saving.save, answer) }
                } else {
                    act("save \(at) arrives") { desk in
                        if desk.product == saving.save.over {
                            desk.hold(saving.save.text)
                            desk.saves[at].answer = .saved
                        } else {
                            desk.saves[at].answer = .changed(desk.product)
                        }
                    }
                }
                if !saving.gaveUp {
                    act("save \(at) given up on") { $0.saves[at].gaveUp = true; $0.draft.answered(saving.save, .unanswered) }
                }
            }
            return all
        }
    }

    @Test func everyOrderKeepsTheWords() {
        var seen: Set<Desk> = [Desk()]
        var left: [(desk: Desk, by: [String])] = [(Desk(), [])]
        while let (desk, by) = left.popLast() {
            for (act, next, own) in desk.next() {
                // What replaces the words on screen, but by the person's own act, replaces only words the product held.
                if !own, next.draft.text != desk.draft.text, !desk.held {
                    Issue.record("“\(desk.draft.text)” was lost by \((by + [act]).joined(separator: ", "))")
                    return
                }
                // With nothing on its way, words said to be saved were.
                if next.saves.isEmpty, next.reads.isEmpty, !next.draft.isChanged, !next.held {
                    Issue.record("“\(next.draft.text)” was said to be saved by \((by + [act]).joined(separator: ", "))")
                    return
                }
                if next.astray {
                    Issue.record("the next save isn't over the product's own text by \((by + [act]).joined(separator: ", "))")
                    return
                }
                if seen.insert(next).inserted { left.append((next, by + [act])) }
            }
        }
        #expect(seen.count > 10_000)
    }
}
