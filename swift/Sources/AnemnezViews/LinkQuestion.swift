import Foundation

/// What a person is asked before a link opens: nothing follows a link without their yes, and the question names where it
/// goes, since a link's words are its author's and may name another place. Pure, so every face asks in the same words.
struct LinkQuestion: Equatable {
    let url: URL
    /// Whether it may open at all. A `file:`, a settings address or another app's handler launches something or mounts a
    /// share, which no question makes safe.
    let opens: Bool
    let title: String
    let detail: String

    private static let schemes: Set<String> = ["http", "https", "mailto"]

    init(_ url: URL) {
        self.url = url
        let scheme = url.scheme?.lowercased() ?? ""
        let mail = scheme == "mailto"
        let name = mail ? url.namedMailbox : url.namedHost
        // A mail link that names nobody in its address says whom it writes to only in its query, so it is refused.
        opens = Self.schemes.contains(scheme) && !name.isEmpty
        guard opens else {
            title = "This link can't be opened"
            detail = "Only web and mail links open from here, and each has to name where it goes.\n\n\(url.absoluteString)"
            return
        }
        let others = mail && url.writesToOthers
        title = mail ? "Write to \(name)\(others ? " and others" : "")?" : "Open \(name)?"
        let hidden = name.contains("%") || name.lowercased().split { ".@,".contains($0) }.contains { $0.hasPrefix("xn--") }
        let warning = hidden ? "This name has characters that can imitate another. Check it is the one you mean.\n\n" : ""
        let more = others ? "This link adds people to write to, in its own text below.\n\n" : ""
        detail = warning + more + url.absoluteString
    }
}

extension URL {
    /// Its host in ASCII, so a look-alike never reads as the name it copies: an international one in its encoded form
    /// (`xn--`), and any escape left as the link wrote it unless it only spells what a host may hold, so a space or a
    /// slash is never drawn as one. Empty when it has none.
    var namedHost: String {
        let plain = host(percentEncoded: false) ?? ""
        let holds = plain.unicodeScalars.allSatisfy { $0.isASCII && ($0.properties.isAlphabetic || "0123456789.-_:[]".unicodeScalars.contains($0)) }
        return holds ? plain : host(percentEncoded: true) ?? ""
    }

    /// Whom a mail link writes to, exactly as it spells it: what stands before its query. Read from the link's own text,
    /// since one the Markdown parser made has no `path` at all (J m/0000000000105285).
    var namedMailbox: String {
        let address = absoluteString.drop { $0 != ":" }.dropFirst().prefix { $0 != "?" && $0 != "#" }
        return address.addingPercentEncoding(withAllowedCharacters: Self.printable) ?? ""
    }

    /// Whether a mail link's query adds people to the one its address names (RFC 6068: `to`, `cc` and `bcc`, in any case
    /// and however it escapes them).
    var writesToOthers: Bool {
        let query = absoluteString.drop { $0 != "?" }.dropFirst().prefix { $0 != "#" }
        return query.split(separator: "&").contains { field in
            let parts = field.split(separator: "=", maxSplits: 1)
            let name = String(parts.first ?? "")
            return parts.count == 2 && ["to", "cc", "bcc"].contains((name.removingPercentEncoding ?? name).lowercased())
        }
    }

    /// Printable ASCII: all of a link's own text that is drawn as it is, `%` among it.
    private static let printable = CharacterSet(charactersIn: "!"..."~")
}
