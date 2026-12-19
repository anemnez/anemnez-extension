import Testing

@testable import AnemnezViews

@Suite("A draft keeps the person's words through a save")
struct MarkdownDraftTests {
    private func typed(_ text: String = "mine") -> MarkdownDraft {
        var draft = MarkdownDraft("old")
        draft.write(text, over: draft.text)
        return draft
    }

    @Test func aSaveThatLandsIsWhatIsSaved() {
        var draft = typed()
        #expect(draft.save()?.text == "mine" && draft.save() == nil, "one at a time")
        draft.write("mine, and more", over: draft.text)
        draft.answered(.saved)
        #expect(draft.saved == "mine" && draft.text == "mine, and more" && draft.canSave && draft.says == nil)
    }

    @Test func oneThatDoesNotKeepsTheWordsAndSaysWhich() {
        for answer in [MarkdownDraft.Answer.changed("theirs"), .refused("It is too long."), .unanswered] {
            var draft = typed()
            _ = draft.save()
            draft.answered(answer)
            #expect(draft.text == "mine" && draft.isChanged && draft.says != nil, "\(answer)")
        }
        #expect(typed().says == nil)
        // Undone back to what is saved, nothing is said: there is nothing to save.
        var undone = typed()
        _ = undone.save()
        undone.answered(.refused("It is too long."))
        undone.write("old", over: undone.text)
        #expect(!undone.isChanged && undone.says == nil)
    }

    /// An unanswered save is settled by the read: our words there, it landed; the old ones, it is sent again.
    @Test func anUnansweredSaveIsSettledByTheRead() {
        var draft = typed()
        _ = draft.save()
        draft.answered(.unanswered)
        var again = draft
        draft.read("mine")
        #expect(!draft.isChanged && draft.says == nil)
        again.read("old")
        #expect(again.save()?.text == "mine")
        // Our words, more typed since: ours landed, and what was added isn't someone else's change.
        var on = typed()
        _ = on.save()
        on.write("mine, and more", over: on.text)
        on.answered(.unanswered)
        on.read("mine")
        #expect(on.theirs == nil && on.saved == "mine" && on.canSave)
        // Sent again before that read: refused over our own words, which are no one else's.
        var late = typed()
        _ = late.save()
        late.answered(.unanswered)
        late.write("mine, and more", over: late.text)
        _ = late.save()
        late.answered(.changed("mine"))
        #expect(late.theirs == nil && late.saved == "mine" && late.save()?.text == "mine, and more")
    }

    @Test func aReadTakesOnlyWhatIsSaved() {
        var clean = MarkdownDraft("old")
        clean.read("new")
        #expect(clean.text == "new" && !clean.isChanged)
        var draft = typed()
        draft.read("old")
        #expect(draft.theirs == nil && draft.canSave)
        draft.read("theirs")
        #expect(draft.text == "mine" && draft.theirs == "theirs" && draft.save() == nil, "the person chooses first")
        draft.keepMine()
        #expect(draft.saved == "theirs" && draft.save()?.text == "mine")
    }

    /// M's [an-answer-is-its-own-saves]: a save a read already settled is answered late, with the next one on its way.
    @Test func anAnswerIsItsOwnSavesAlone() throws {
        var draft = typed("a")
        let firstSent = draft.save()
        let first = try #require(firstSent)
        draft.read("a")
        draft.write("ab", over: draft.text)
        let secondSent = draft.save()
        let second = try #require(secondSent)
        #expect(second.over == "a")
        draft.answered(first, .saved)
        #expect(draft.isChanged && draft.saved == "a")
        draft.answered(second, .changed("theirs"))
        #expect(draft.text == "ab" && draft.theirs == "theirs")
    }

    /// M's [an-old-read-undoes-a-save]: a read begun before the product last said something new isn't taken, and says so.
    @Test func aReadFromBeforeTheLastAnswerIsNotTaken() {
        var draft = typed()
        let before = draft.mark
        _ = draft.save()
        draft.answered(.saved)
        #expect(!draft.read("old", since: before) && draft.text == "mine" && !draft.isChanged)
        #expect(draft.read("theirs", since: draft.mark) && draft.text == "theirs")
    }

    /// M's [mine-kept-during-a-save]: theirs came after the words on their way, so once kept, mine is still to save.
    @Test func mineKeptDuringASaveIsStillToSave() {
        var draft = typed()
        _ = draft.save()
        draft.read("theirs")
        draft.keepMine()
        draft.answered(.saved)
        #expect(draft.saved == "theirs" && draft.isChanged)
        draft.read("later")
        #expect(draft.text == "mine" && draft.theirs == "later")
    }

    /// M's [changed-to-the-same] and [equal-is-by-bytes].
    @Test func aRefusalIsSaidAndAnAccentWrittenOtherwiseIsAnotherText() {
        var draft = typed()
        _ = draft.save()
        draft.answered(.changed("old"))
        #expect(draft.says != nil && draft.canSave)
        var word = MarkdownDraft("caf\u{E9}")
        word.read("cafe\u{301}")
        #expect(word.text.utf8.elementsEqual("cafe\u{301}".utf8))
    }

    /// Ergon keeps a description without the blank space at its ends, so read back it is the words that were saved.
    @Test func blankEndsDroppedByTheProductAreNoOnesChange() {
        var draft = typed("mine\n")
        _ = draft.save()
        draft.write("mine\nand more", over: draft.text)
        draft.answered(.saved)
        draft.read("mine")
        #expect(draft.theirs == nil && draft.canSave)
        var still = typed("mine\n")
        _ = still.save()
        still.answered(.unanswered)
        still.read("mine")
        #expect(still.text == "mine\n" && !still.isChanged && still.says == nil)
    }

    /// M's [over-is-the-products-own-text]: the next save is over the product's own bytes, learned from a read or from a
    /// refusal, or a product that judges by them would refuse it for good.
    @Test func aSaveIsOverTheProductsOwnText() {
        for byRead in [true, false] {
            var draft = typed("mine\n")
            _ = draft.save()
            draft.answered(.saved)
            if byRead { draft.read("mine") }
            draft.write("mine\nand more", over: draft.text)
            let first = draft.save()
            if !byRead { draft.answered(.changed("mine")) }
            let over = byRead ? first?.over : draft.save()?.over
            #expect(over?.utf8.elementsEqual("mine".utf8) == true, "by a read: \(byRead)")
        }
    }

    /// M's [an-indent-is-a-change]: four spaces before the first line make it code.
    @Test func blankSpaceAtTheStartIsAChange() {
        #expect(typed("    old").canSave && !typed("old  \n").isChanged)
    }

    /// M's [two-unheard]: either of two saves never answered may be what is read back.
    @Test func everySaveNotAnsweredIsTheirsToReadBack() {
        var draft = typed("a")
        for text in ["ab", "abc"] {
            _ = draft.save()
            draft.answered(.unanswered)
            draft.write(text, over: draft.text)
        }
        draft.read("a")
        #expect(draft.theirs == nil && draft.saved == "a" && draft.canSave)
    }

    /// Someone else's text read while a save is on its way came after it when it landed, and refused it when it didn't.
    @Test func theirsReadDuringASave() {
        var landed = typed()
        _ = landed.save()
        landed.read("theirs")
        var refused = landed
        landed.answered(.saved)
        #expect(landed.text == "theirs" && !landed.isChanged && landed.theirs == nil)
        refused.answered(.changed("theirs"))
        #expect(refused.text == "mine" && refused.theirs == "theirs")
        // Refused over our own words, sent before: whose is newer isn't known, so the choice they were shown stands.
        var ours = typed()
        _ = ours.save()
        ours.answered(.unanswered)
        _ = ours.save()
        ours.read("theirs")
        ours.answered(.changed("mine"))
        #expect(ours.theirs == "theirs" && ours.isChanged)
    }
}

extension MarkdownDraft {
    /// The save on its way answered, by a face that never mixes them up.
    mutating func answered(_ answer: Answer) {
        if let sending { answered(sending, answer) }
    }

    /// A read begun and answered at once.
    mutating func read(_ now: String) { read(now, since: mark) }
}
