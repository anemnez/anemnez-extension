import Foundation

/// One change the editor makes to the Markdown being written: `with` in place of `range`, then `select` selected. A value,
/// so the text view makes it as typing is made, and a person undoes it as they undo typing. Ranges are UTF-16, as the
/// platforms' text views count.
struct MarkdownEdit: Equatable, Sendable {
    var range: NSRange
    var with: String
    var select: NSRange
}

/// What an editor's buttons do to the text selected.
enum MarkdownAction: CaseIterable, Sendable {
    case bold, italic, code, link, heading, bullets, numbers, boxes

    /// The change this makes to `text` with `selected` selected. The same again takes it off, but for a link.
    func edit(_ text: String, _ selected: NSRange) -> MarkdownEdit {
        let all = text as NSString
        let at = NSRange(location: min(selected.location, all.length), length: 0)
        let selected = NSMaxRange(selected) <= all.length ? selected : at
        return switch self {
        case .bold: Self.marked(all, selected, "**")
        case .italic: Self.marked(all, selected, "_")
        case .code: Self.marked(all, selected, "`")
        case .link: Self.linked(all, selected)
        case .heading: Self.lined(all, selected, .heading)
        case .bullets: Self.lined(all, selected, .bullet)
        case .numbers: Self.lined(all, selected, .number(1))
        case .boxes: Self.lined(all, selected, .box)
        }
    }

    private static func marked(_ all: NSString, _ selected: NSRange, _ mark: String) -> MarkdownEdit {
        let n = (mark as NSString).length
        var said = all.substring(with: selected) as NSString
        var selected = selected
        let end = NSMaxRange(selected)
        // Marked already, the marks selected with the words or standing around them, when the two are one pair's.
        if said.length >= 2 * n, said.hasPrefix(mark), said.hasSuffix(mark), isOnePair(said, mark) {
            let inner = said.substring(with: NSRange(location: n, length: said.length - 2 * n))
            return MarkdownEdit(range: selected, with: inner, select: NSRange(location: selected.location, length: said.length - 2 * n))
        }
        if selected.location >= n, end + n <= all.length,
            all.substring(with: NSRange(location: selected.location - n, length: n)) == mark,
            all.substring(with: NSRange(location: end, length: n)) == mark {
            let around = NSRange(location: selected.location - n, length: selected.length + 2 * n)
            if isOnePair(all.substring(with: around) as NSString, mark) {
                return MarkdownEdit(range: around, with: said as String, select: NSRange(location: around.location, length: said.length))
            }
            (selected, said) = (around, all.substring(with: around) as NSString)
        }
        // Words marked among these join the one mark around them all.
        said = pairs(mark).stringByReplacingMatches(in: said as String, range: NSRange(location: 0, length: said.length), withTemplate: "$1") as NSString
        return MarkdownEdit(
            range: selected, with: mark + (said as String) + mark, select: NSRange(location: selected.location + n, length: said.length))
    }

    /// Words between two marks: one that opens stands before its words, one that closes after them, neither inside a word.
    private static func pairs(_ mark: String) -> NSRegularExpression {
        let mark = NSRegularExpression.escapedPattern(for: mark)
        // Built of the three marks above, so it always compiles.
        return try! NSRegularExpression(pattern: "(?<!\\w)\(mark)(?=\\S)(.+?)(?<=\\S)\(mark)(?!\\w)")
    }

    /// Whether the marks `said` starts and ends with are each other's, not those of two words marked apart.
    private static func isOnePair(_ said: NSString, _ mark: String) -> Bool {
        let all = NSRange(location: 0, length: said.length)
        return pairs(mark).firstMatch(in: said as String, range: all).map { $0.range == all } ?? true
    }

    /// `[words](address)`, with whichever of the two is still to be written selected.
    private static func linked(_ all: NSString, _ selected: NSRange) -> MarkdownEdit {
        let said = all.substring(with: selected)
        let length = (said as NSString).length
        if said.hasPrefix("https://") || said.hasPrefix("http://"), !said.contains(where: \.isWhitespace) {
            return MarkdownEdit(range: selected, with: "[](\(said))", select: NSRange(location: selected.location + 1, length: 0))
        }
        let address = "https://"
        return MarkdownEdit(
            range: selected, with: "[\(said)](\(address))",
            select: NSRange(location: selected.location + length + 3, length: (address as NSString).length))
    }

    /// Each line selected opened with `kind`, in place of what opens it now; taken off when every one has it.
    private static func lined(_ all: NSString, _ selected: NSRange, _ kind: LineOpening.Kind) -> MarkdownEdit {
        var range = all.lineRange(for: selected)
        if range.length > 0, all.substring(with: NSRange(location: NSMaxRange(range) - 1, length: 1)) == "\n" { range.length -= 1 }
        let lines = all.substring(with: range).components(separatedBy: "\n").map(LineOpening.init)
        let written = lines.filter { !$0.rest.isEmpty || $0.kind != nil }
        let off = !written.isEmpty && written.allSatisfy { $0.kind?.same(as: kind) == true }
        var count = 0
        let made = lines.map { line -> String in
            // A blank line among others stays blank.
            if lines.count > 1, line.rest.isEmpty, line.kind == nil { return line.said }
            if off { return line.indent + line.rest }
            count += 1
            // As its writer opened it: a box already ticked, another bullet, a deeper heading. A number is its place's.
            if let has = line.kind, has.same(as: kind), has == kind { return line.said }
            let opens = if case .number = kind { LineOpening.Kind.number(count) } else { kind }
            return line.indent + opens.mark + line.rest
        }
        let with = made.joined(separator: "\n")
        let end = range.location + (with as NSString).length
        // One line keeps the cursor at its end; several stay selected, so the next button acts on them too.
        let select = lines.count > 1 ? NSRange(location: range.location, length: end - range.location) : NSRange(location: end, length: 0)
        return MarkdownEdit(range: range, with: with, select: select)
    }
}

extension MarkdownEdit {
    /// What Return does at `selected` when its line opens a list: the next line opens as it does, and Return on an item
    /// with nothing in it ends the list. Nil where Return is only Return.
    static func newline(_ text: String, _ selected: NSRange) -> MarkdownEdit? {
        let all = text as NSString
        guard selected.length == 0, selected.location <= all.length else { return nil }
        let start = all.lineRange(for: NSRange(location: selected.location, length: 0)).location
        let before = LineOpening(all.substring(with: NSRange(location: start, length: selected.location - start)))
        guard let next = before.kind?.next else { return nil }
        let line = all.lineRange(for: NSRange(location: selected.location, length: 0))
        let after = all.substring(with: NSRange(location: selected.location, length: NSMaxRange(line) - selected.location))
        if before.rest.isEmpty, after.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            let opened = NSRange(location: start, length: selected.location - start)
            return MarkdownEdit(range: opened, with: "", select: NSRange(location: start, length: 0))
        }
        let with = "\n" + before.indent + before.again(next)
        return MarkdownEdit(
            range: selected, with: with, select: NSRange(location: selected.location + (with as NSString).length, length: 0))
    }
}

/// How one line opens: its indent, the mark that makes it a heading or an item, and the rest of it.
struct LineOpening: Equatable {
    enum Kind: Equatable {
        case heading, bullet, box, number(Int)

        var mark: String {
            switch self {
            case .heading: "## "
            case .bullet: "- "
            case .box: "- [ ] "
            case let .number(n): "\(n). "
            }
        }

        /// How the line after one of these opens; nil after a heading.
        var next: Kind? {
            switch self {
            case .heading: nil
            case .bullet, .box: self
            case let .number(n): .number(n + 1)
            }
        }

        func same(as other: Kind) -> Bool {
            if case .number = self, case .number = other { return true }
            return self == other
        }
    }

    let said: String
    let indent: String
    let kind: Kind?
    let rest: String
    /// The character its bullet is, since another starts a new list.
    private let bullet: String

    /// The mark of a `next` line after this one.
    func again(_ next: Kind) -> String {
        switch next {
        case .bullet, .box: bullet + next.mark.dropFirst()
        case .heading, .number: next.mark
        }
    }

    init(_ said: String) {
        self.said = said
        indent = String(said.prefix { $0 == " " || $0 == "\t" })
        let line = said.dropFirst(indent.count)
        let digits = line.prefix { $0.isASCII && $0.isNumber }
        let hashes = line.prefix { $0 == "#" }
        func rest(after n: Int) -> String { String(line.dropFirst(n)) }
        bullet = String(line.prefix(1))
        let bulleted = ["- ", "* ", "+ "].contains(where: line.hasPrefix)
        if bulleted, ["[ ] ", "[x] ", "[X] "].contains(where: line.dropFirst(2).hasPrefix) {
            (kind, self.rest) = (.box, rest(after: 6))
        } else if bulleted {
            (kind, self.rest) = (.bullet, rest(after: 2))
        } else if (1...9).contains(digits.count), let n = Int(digits), line.dropFirst(digits.count).hasPrefix(". ") {
            (kind, self.rest) = (.number(n), rest(after: digits.count + 2))
        } else if (1...6).contains(hashes.count), line.dropFirst(hashes.count).hasPrefix(" ") {
            (kind, self.rest) = (.heading, rest(after: hashes.count + 1))
        } else {
            (kind, self.rest) = (nil, String(line))
        }
    }
}
