import Foundation

// The extension's protos a Swift face's own protos import, and what writing them into the face's proto directory
// does (ergon:M/swift-protos-plugin; W m/83888, M m/83893): the Swift twin of Rust's `protos::write_all`, the one
// writer. grpc-swift-protobuf's generator gives protoc only its own config's directory, never a dependency's protos,
// so a face's `import "anemnez/extension/v1/options.proto"` resolves only when the file sits beside its own.
//
// Pure: the `anemnez-protos` command plugin reads the files and writes what this says. The plugin links this file,
// never a copy of it.

/// Where every extension proto lives under an include root.
public let extensionProtoDir = "anemnez/extension/v1"

/// The extension protos `text` imports, by file name (`options.proto`), in the order it imports them: a plain,
/// `public` or `weak` import alike (E m/83946), since protoc resolves each.
public func extensionImports(of text: String) -> [String] {
    let path = "\"\(extensionProtoDir)/"
    return text.split(separator: "\n").compactMap { line -> String? in
        var rest = Substring(line.trimmingCharacters(in: .whitespaces))
        guard rest.hasPrefix("import ") else { return nil }
        rest = rest.dropFirst("import ".count).drop(while: { $0 == " " })
        for modifier in ["public ", "weak "] where rest.hasPrefix(modifier) {
            rest = rest.dropFirst(modifier.count).drop(while: { $0 == " " })
        }
        guard rest.hasPrefix(path) else { return nil }
        let name = rest.dropFirst(path.count)
        guard let end = name.firstIndex(of: "\"") else { return nil }
        return String(name[..<end])
    }
}

/// What one target needs and what it holds, judged: each needed proto written fresh, left as it is, or refused.
public struct Plan: Equatable, Sendable {
    /// Needed and absent or different: written (or, under `--check`, refused by name).
    public var stale: [String] = []
    /// Needed and the same bytes as the pinned extension's.
    public var current: [String] = []
    /// Imported but no such extension proto: refused by name, whatever the mode.
    public var unknown: [String] = []
    /// Held in the target's extension directory but no longer needed (an import removed, or a file a bump dropped):
    /// refused under `--check`, and named, never deleted, when writing (J m/83944).
    public var orphaned: [String] = []

    public init(stale: [String] = [], current: [String] = [], unknown: [String] = [], orphaned: [String] = []) {
        self.stale = stale
        self.current = current
        self.unknown = unknown
        self.orphaned = orphaned
    }
}

/// The plan for a target whose own protos are `own` (its texts), given the pinned extension's protos `pinned` (file
/// name to text) and what the target already holds in its extension directory `held` (every `.proto` there, file name
/// to text). Needed is every extension proto its own protos import, and every one those import in turn; anything else
/// held is orphaned.
public func plan(own: [String], pinned: [String: String], held: [String: String]) -> Plan {
    var needed: [String] = []
    var queue = own.flatMap(extensionImports(of:))
    var result = Plan()
    while let name = queue.first {
        queue.removeFirst()
        if needed.contains(name) || result.unknown.contains(name) { continue }
        guard let text = pinned[name] else {
            result.unknown.append(name)
            continue
        }
        needed.append(name)
        queue.append(contentsOf: extensionImports(of: text))
    }
    for name in needed {
        if held[name] == pinned[name] { result.current.append(name) } else { result.stale.append(name) }
    }
    result.orphaned = held.keys.filter { !needed.contains($0) }.sorted()
    return result
}

/// The refusal a plan says, or `nil` when it has none: unknown imports always; stale and orphaned copies only under
/// `check`.
public func refusal(_ plan: Plan, target: String, check: Bool) -> String? {
    var said: [String] = []
    if !plan.unknown.isEmpty {
        said.append(
            "extension-proto-unknown: \(target) imports \(plan.unknown.map { "\(extensionProtoDir)/\($0)" }.joined(separator: ", ")), which the pinned anemnez-extension doesn't ship"
        )
    }
    if check, !plan.stale.isEmpty {
        said.append(
            "extension-proto-stale: \(target)'s \(plan.stale.joined(separator: ", ")) differ from the pinned anemnez-extension's: run `swift package --allow-writing-to-package-directory anemnez-protos`"
        )
    }
    if check, !plan.orphaned.isEmpty {
        said.append(
            "extension-proto-orphaned: \(target) holds \(plan.orphaned.joined(separator: ", ")), which no proto of its own imports: delete it from \(extensionProtoDir)/"
        )
    }
    return said.isEmpty ? nil : said.joined(separator: "\n")
}
