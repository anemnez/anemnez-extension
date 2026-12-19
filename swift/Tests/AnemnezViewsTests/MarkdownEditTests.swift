import Foundation
import Testing

@testable import AnemnezViews

/// `«` and `»` stand around what is selected; one `|` is the cursor.
private func read(_ drawn: String) -> (String, NSRange) {
    if let at = drawn.firstRange(of: "|") {
        let before = String(drawn[..<at.lowerBound])
        return (before + drawn[at.upperBound...], NSRange(location: before.utf16.count, length: 0))
    }
    let parts = drawn.split(separator: /[«»]/, omittingEmptySubsequences: false).map(String.init)
    return (parts.joined(), NSRange(location: parts[0].utf16.count, length: parts[1].utf16.count))
}

private func drawn(_ text: String, _ selected: NSRange) -> String {
    let all = text as NSString
    let before = all.substring(to: selected.location), after = all.substring(from: NSMaxRange(selected))
    return selected.length == 0 ? "\(before)|\(after)" : "\(before)«\(all.substring(with: selected))»\(after)"
}

private func made(_ edit: MarkdownEdit, _ text: String) -> String {
    drawn((text as NSString).replacingCharacters(in: edit.range, with: edit.with), edit.select)
}

private func after(_ action: MarkdownAction, _ from: String) -> String {
    let (text, selected) = read(from)
    return made(action.edit(text, selected), text)
}

@Suite("An editor's buttons write Markdown")
struct MarkdownEditTests {
    @Test(arguments: [
        (MarkdownAction.bold, "a «b» c", "a **«b»** c"),
        (.bold, "a **«b»** c", "a «b» c"),
        (.bold, "a «**b**» c", "a «b» c"),
        (.bold, "a |", "a **|**"),
        (.bold, "**|**", "|"),
        (.italic, "«é👩‍👧 x»", "_«é👩‍👧 x»_"),
        (.code, "«a»", "`«a»`"),
        (.link, "see «the plan» now", "see [the plan](«https://») now"),
        (.link, "«https://a.example/b»", "[|](https://a.example/b)"),
        (.link, "|", "[](«https://»)"),
        (.heading, "a\nb|c\nd", "a\n## bc|\nd"),
        (.heading, "### b|", "b|"),
        (.bullets, "|", "- |"),
        (.bullets, "«a\n\n  1. b»\nc", "«- a\n\n  - b»\nc"),
        (.bullets, "«- a\n* b»", "«a\nb»"),
        (.numbers, "«a\n- b\n- [x] c»", "«1. a\n2. b\n3. c»"),
        (.numbers, "«4. a\n5. b»", "«a\nb»"),
        (.boxes, "- a|", "- [ ] a|"),
        (.boxes, "- [x] a|", "a|"),
        (.boxes, "«- [x] done\nnew»", "«- [x] done\n- [ ] new»"),
        (.bullets, "«* a\nb»", "«* a\n- b»"),
        (.heading, "«### a\nb»", "«### a\n## b»"),
        (.bold, "«**a** and **b**»", "**«a and b»**"),
        (.bold, "**«a** and **b»**", "**«a and b»**"),
        (.bold, "«a **b** c»", "**«a b c»**"),
        (.code, "«`a` and `b`»", "`«a and b»`"),
        (.italic, "«_snake_case_»", "«snake_case»"),
    ])
    func aButtonWrites(action: MarkdownAction, from: String, to: String) {
        #expect(after(action, from) == to)
    }

    /// Return goes on with the list its line opens, and on an empty item ends it.
    @Test(arguments: [
        ("- a|", "- a\n- |"),
        ("- a|b", "- a\n- |b"),
        ("  9. a|\nb", "  9. a\n  10. |\nb"),
        ("- [x] done|", "- [x] done\n- [ ] |"),
        ("* a|", "* a\n* |"),
        ("+ [x] a|", "+ [x] a\n+ [ ] |"),
        ("- a\n- |", "- a\n|"),
        ("- a\n- [ ] |\nb", "- a\n|\nb"),
    ])
    func returnGoesOnWithAList(from: String, to: String) throws {
        let (text, selected) = read(from)
        #expect(made(try #require(MarkdownEdit.newline(text, selected)), text) == to)
    }

    @Test(arguments: ["a|", "|- a", "# a|", "-a|", "12345678901234567890. a|", "«- a»", "|"])
    func elsewhereReturnIsOnlyReturn(from: String) {
        let (text, selected) = read(from)
        #expect(MarkdownEdit.newline(text, selected) == nil)
    }

    /// Any action on any selection, sound or past the end, makes a change the text can take.
    @Test func everyEditFitsItsText() {
        for text in ["", "\n", "- \n\n1. a\r\nb", "**👩‍👧**\n"] {
            let n = text.utf16.count
            for from in 0...n + 1 {
                for to in from...n + 1 {
                    for action in MarkdownAction.allCases {
                        let edit = action.edit(text, NSRange(location: from, length: to - from))
                        #expect(NSMaxRange(edit.range) <= n)
                        #expect(NSMaxRange(edit.select) <= n - edit.range.length + edit.with.utf16.count)
                    }
                }
            }
        }
    }
}
