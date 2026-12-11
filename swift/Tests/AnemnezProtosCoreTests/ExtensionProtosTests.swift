import Testing

@testable import AnemnezProtosCore

private let options = "syntax = \"proto3\";\nimport \"google/protobuf/descriptor.proto\";\nmessage FieldOptions {}\n"
private let events = "syntax = \"proto3\";\nimport \"anemnez/extension/v1/options.proto\";\nmessage Event {}\n"
private let pinned = ["options.proto": options, "events.proto": events]

/// A face's own protos name what they need: only extension imports, in order, never google's or the face's own.
@Test func aProtosExtensionImportsAreReadFromItsImportLines() {
    let rooms = """
        syntax = "proto3";
        import "google/protobuf/empty.proto";
          import "anemnez/extension/v1/options.proto";
        import "stoa/v1/common.proto";
        import "anemnez/extension/v1/events.proto";
        """
    #expect(extensionImports(of: rooms) == ["options.proto", "events.proto"])
}

/// A `public` or `weak` import names the file as a plain one does, so it is written too, never left for protoc to miss
/// (E m/83946). SEEN RED reading plain imports only.
@Test func aPublicOrWeakImportIsReadAsAPlainOne() {
    let text = """
        import public "anemnez/extension/v1/options.proto";
        import weak  "anemnez/extension/v1/events.proto";
        import publicity "anemnez/extension/v1/nope.proto";
        """
    #expect(extensionImports(of: text) == ["options.proto", "events.proto"])
}

/// Needed is what the face imports and what those import in turn, each once: an absent or different copy is stale,
/// the same bytes current, and an import the extension doesn't ship unknown.
@Test func aTargetsPlanNamesEachNeededProtoStaleOrCurrent() {
    let own = ["import \"anemnez/extension/v1/events.proto\";\nimport \"anemnez/extension/v1/options.proto\";"]
    #expect(plan(own: own, pinned: pinned, held: [:]) == Plan(stale: ["events.proto", "options.proto"]))
    let held = ["events.proto": events, "options.proto": options + "// edited\n"]
    #expect(plan(own: own, pinned: pinned, held: held) == Plan(stale: ["options.proto"], current: ["events.proto"]))
    let missing = ["import \"anemnez/extension/v1/nope.proto\";"]
    #expect(plan(own: missing, pinned: pinned, held: [:]) == Plan(unknown: ["nope.proto"]))
    #expect(plan(own: ["syntax = \"proto3\";"], pinned: pinned, held: [:]) == Plan(), "a target that imports none")
}

/// Unknown is refused whatever the mode; stale only under --check, naming the fix (rule 15). SEEN RED with the check
/// mode ignored.
@Test func aCheckRefusesAStaleCopyNamingTheFix() {
    let stale = Plan(stale: ["options.proto"])
    #expect(refusal(stale, target: "StoaClient", check: false) == nil, "writing fixes it")
    let said = refusal(stale, target: "StoaClient", check: true)
    #expect(said?.hasPrefix("extension-proto-stale: StoaClient's options.proto differ") == true)
    #expect(said?.contains("anemnez-protos") == true)
    let unknown = refusal(Plan(unknown: ["nope.proto"]), target: "StoaClient", check: false)
    #expect(unknown?.hasPrefix("extension-proto-unknown: StoaClient imports anemnez/extension/v1/nope.proto") == true)
    #expect(refusal(Plan(current: ["options.proto"]), target: "StoaClient", check: true) == nil)
}

/// A copy held but no longer imported (an import removed, or a file a bump dropped) is orphaned: named, refused under
/// --check with its fix, never left silently (J m/83944). SEEN RED with orphans unread.
@Test func aHeldCopyNoLongerImportedIsOrphaned() {
    let own = ["import \"anemnez/extension/v1/options.proto\";"]
    let held = ["options.proto": options, "events.proto": events, "gone.proto": "// dropped\n"]
    let judged = plan(own: own, pinned: pinned, held: held)
    #expect(judged == Plan(current: ["options.proto"], orphaned: ["events.proto", "gone.proto"]))
    #expect(refusal(judged, target: "StoaClient", check: false) == nil, "writing names it, never deletes it")
    let said = refusal(judged, target: "StoaClient", check: true)
    #expect(said == "extension-proto-orphaned: StoaClient holds events.proto, gone.proto, which no proto of its own imports: delete it from anemnez/extension/v1/")
}
