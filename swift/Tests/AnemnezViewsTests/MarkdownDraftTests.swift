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
        #expect(draft.save() == "mine" && draft.save() == nil, "one at a time")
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
        #expect(again.save() == "mine")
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
        #expect(late.theirs == nil && late.saved == "mine" && late.save() == "mine, and more")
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
        #expect(draft.saved == "theirs" && draft.save() == "mine")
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
    }
}
