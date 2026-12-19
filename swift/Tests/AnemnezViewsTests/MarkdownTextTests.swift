import Foundation
import Testing

@testable import AnemnezViews

private func shown(_ text: String) -> AttributedString { MarkdownText.safe(text) }
private func words(_ text: String) -> String { String(shown(text).characters) }

@Suite("Markdown is made safe before a view sees it")
struct MarkdownTextTests {
    /// A remote image is a read receipt: wherever it stands, its words stay and no address is left to load.
    @Test(arguments: [
        ("a ![a *cat*](https://evil.example/p.png \"t\") b", "a a cat [image from evil.example, not loaded] b"),
        ("![](http://evil.example/p.png)", "[image from evil.example, not loaded]"),
        ("![near](p.png)", "near [image, not loaded]"),
        ("| a |\n|---|\n| ![](http://evil.example/i.png) |", "a[image from evil.example, not loaded]"),
        ("> - ![x](http://evil.example/i.png)", "x [image from evil.example, not loaded]"),
    ])
    func anImageBecomesWords(text: String, said: String) {
        #expect(words(text) == said)
        #expect(shown(text).runs.allSatisfy { $0.imageURL == nil })
    }

    /// An image inside a link keeps the link and still names nothing to load.
    @Test func aLinkedImageStaysALink() {
        let runs = shown("[![pic](http://evil.example/j.png)](https://a.example)").runs
        #expect(runs.allSatisfy { $0.imageURL == nil })
        #expect(runs.contains { $0.link?.absoluteString == "https://a.example" })
    }

    @Test func htmlStaysAsItsCharacters() {
        #expect(words("a <b>c</b>") == "a <b>c</b>")
        #expect(words("a\n\n<script>alert(1)</script>\n\nb").contains("<script>alert(1)</script>"))
        #expect(words("<!-- kept -->").contains("<!-- kept -->"))
    }

    /// A code block names no language, at any depth, and keeps its text and its place.
    @Test func codeNamesNoLanguage() throws {
        let code = shown("- one\n\n  ```swift\n  let a = 1\n  ```")
        let block = try #require(code.runs.first { String(code[$0.range].characters).contains("let a = 1") })
        let kinds = try #require(block.presentationIntent).components.map(\.kind)
        #expect(kinds == [.codeBlock(languageHint: nil), .listItem(ordinal: 1), .unorderedList])
        #expect(String(code[block.range].characters) == "let a = 1\n")
    }

    /// A list item's box is drawn, and brackets anywhere else are only brackets.
    @Test func aBoxIsDrawnWhereAnItemOpensWithOne() {
        #expect(words("- [ ] a\n- [x] b [ ] c\n- d **e**[ ] f") == "\u{2610} a\u{2611} b [ ] cd e[ ] f")
        #expect(words("[ ] a") == "[ ] a")
    }

    /// Everything but images and languages is as the parser gave it.
    @Test func theRestIsUntouched() throws {
        let text = "# T\n\nOne **two** [three](https://a.example)\n\n1. x\n2. y\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n> q"
        #expect(shown(text) == (try AttributedString(markdown: text)))
    }
}

@Suite("A link is asked about before it opens")
struct LinkQuestionTests {
    /// What is asked of `link` as a person meets it, through the parser the view uses, and as a URL made by hand: the two
    /// differ in what they say of themselves, so each row holds both to the same words (J m/0000000000105285).
    private func asked(_ link: String) throws -> LinkQuestion {
        let byHand = LinkQuestion(try #require(URL(string: link)))
        let met = try #require(MarkdownText.safe("[x](\(link))").runs.compactMap(\.link).first, "the parser kept no link")
        let asked = LinkQuestion(met)
        #expect(asked.opens == byHand.opens && asked.title == byHand.title)
        return asked
    }

    @Test func theQuestionNamesWhereItGoes() throws {
        let web = try asked("https://a.example/b?c=d")
        #expect(web.opens && web.title == "Open a.example?" && web.detail == "https://a.example/b?c=d")
        // The name before an @ is never the host.
        #expect(try asked("https://apple.com@evil.example/").title == "Open evil.example?")
        #expect(try asked("http://[::1]:80/").title == "Open ::1?")
        let mail = try asked("mailto:jane+a@a.example?subject=hi")
        #expect(mail.opens && mail.title == "Write to jane+a@a.example?" && !mail.detail.contains("imitate"))
        let bare = try #require(MarkdownText.safe("<jane@a.example>").runs.compactMap(\.link).first)
        #expect(LinkQuestion(bare).title == "Write to jane@a.example?")
    }

    /// A name its author spelled to read as another, or to say more than a name, is shown encoded and called out, in a
    /// mail link as in a web one (M m/0000000000105266, W m/0000000000105268).
    @Test(arguments: [
        ("https://\u{0440}\u{0430}ypal.com/", "Open xn--ypal-43d9g.com?"),
        ("https://%D1%80aypal.com/", "Open %D1%80aypal.com?"),
        ("https://a%0Ab.example/", "Open a%0Ab.example?"),
        ("https://paypal.com%20%20.evil.example/", "Open paypal.com%20%20.evil.example?"),
        ("https://paypal.com%2F.evil.example/", "Open paypal.com%2F.evil.example?"),
        ("mailto:jane@\u{0440}\u{0430}ypal.com", "Write to jane@%D1%80%D0%B0ypal.com?"),
        ("mailto:jane@%D1%80aypal.com", "Write to jane@%D1%80aypal.com?"),
        ("mailto:jane@xn--ypal-43d9g.com", "Write to jane@xn--ypal-43d9g.com?"),
        ("mailto:%E2%80%AEmoc.elppa@evil.example", "Write to %E2%80%AEmoc.elppa@evil.example?"),
        ("mailto:a%0A%0AYour%20session%20ended@b.example", "Write to a%0A%0AYour%20session%20ended@b.example?"),
    ])
    func aNameThatHidesItselfIsCalledOut(link: String, title: String) throws {
        let fake = try asked(link)
        #expect(fake.opens && fake.title == title)
        #expect(fake.detail.hasPrefix("This name has characters that can imitate another."))
    }

    /// A mail link that adds people in its query says so (J m/0000000000105330, M m/0000000000105339).
    @Test(arguments: [
        ("cc=x@evil.example", true), ("subject=a&BCC=x@evil.example", true), ("%62cc=x@evil.example", true), ("to=x@evil.example", true),
        ("subject=cc", false), ("subject=to=x", false), ("cc=", false),
    ])
    func aMailLinkSaysItAddsPeople(query: String, adds: Bool) throws {
        let mail = try asked("mailto:jane@a.example?\(query)")
        #expect(mail.title == "Write to jane@a.example\(adds ? " and others" : "")?")
        #expect(mail.detail.contains("adds people") == adds)
    }

    /// Refused however it was made; some the parser already drops, leaving only their words.
    @Test(arguments: ["file:///etc/passwd", "x-apple.systempreferences:a", "smb://h/s", "ssh://h", "../x", "https:", "javascript:1", "mailto:?to=x@evil.example"])
    func anythingElseIsRefused(link: String) throws {
        let met = MarkdownText.safe("[x](\(link))").runs.compactMap(\.link)
        for url in met + [try #require(URL(string: link))] {
            let no = LinkQuestion(url)
            #expect(!no.opens && no.title == "This link can't be opened" && no.detail.contains(link))
        }
    }
}
