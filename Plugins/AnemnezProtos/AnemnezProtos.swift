// `swift package --allow-writing-to-package-directory anemnez-protos [--target T]... [--check]`
// (ergon:M/swift-protos-plugin; W m/83888, M m/83893).
//
// For each target with a grpc-swift-protobuf config (every one, or those named), it writes the anemnez-extension
// protos the target's own protos import into `anemnez/extension/v1/` beside that config, from the anemnez-extension
// this package resolved, wherever SwiftPM or Xcode keeps it. Commit what it writes. `--check` writes nothing and
// fails by name on a copy that differs from the pinned one, so a bump that changes them is caught, never drifted.
// What to write is ExtensionProtos.swift's (pure, its rows in AnemnezProtosCoreTests); this file only reads and
// writes. Its last line says what it left (rule 13).
import Foundation
import PackagePlugin

@main
struct AnemnezProtos: CommandPlugin {
    func performCommand(context: PluginContext, arguments: [String]) async throws {
        var extractor = ArgumentExtractor(arguments)
        let named = extractor.extractOption(named: "target")
        let check = extractor.extractFlag(named: "check") > 0
        guard let pinned = try pinnedProtos(context.package) else {
            throw Refused(
                "extension-unresolved: \(context.package.displayName) doesn't depend on anemnez-extension: add it to Package.swift's dependencies"
            )
        }
        let configName = "grpc-swift-proto-generator-config.json"
        var said: [String] = []
        var refused: [String] = []
        for target in context.package.targets {
            guard let source = target as? SourceModuleTarget, named.isEmpty || named.contains(target.name) else { continue }
            let configs = source.sourceFiles.filter { $0.url.lastPathComponent == configName }
            for config in configs {
                let root = config.url.deletingLastPathComponent()
                let into = root.appending(path: extensionProtoDir)
                let own = source.sourceFiles
                    .filter { $0.url.pathExtension == "proto" && !$0.url.path.hasPrefix(into.path) }
                    .compactMap { try? String(contentsOf: $0.url, encoding: .utf8) }
                var held: [String: String] = [:]
                for url in (try? protoFiles(in: into)) ?? [] {
                    held[url.lastPathComponent] = try? String(contentsOf: url, encoding: .utf8)
                }
                let judged = plan(own: own, pinned: pinned, held: held)
                if let why = refusal(judged, target: target.name, check: check) {
                    refused.append(why)
                    continue
                }
                var left: [String] = []
                if !check, !judged.stale.isEmpty {
                    try FileManager.default.createDirectory(at: into, withIntermediateDirectories: true)
                    for name in judged.stale {
                        try Data(pinned[name, default: ""].utf8).write(to: into.appending(path: name), options: .atomic)
                    }
                    left.append("wrote \(judged.stale.joined(separator: ", "))")
                }
                if !judged.current.isEmpty { left.append("\(judged.current.joined(separator: ", ")) current") }
                if !judged.orphaned.isEmpty {
                    left.append("\(judged.orphaned.joined(separator: ", ")) no longer imported: delete it (never deleted here)")
                }
                if !left.isEmpty { said.append("\(target.name): " + left.joined(separator: "; ")) }
            }
        }
        if !refused.isEmpty { throw Refused(refused.joined(separator: "\n")) }
        print(said.isEmpty ? "anemnez-protos: no target imports an extension proto; nothing written" : "anemnez-protos: " + said.joined(separator: "; "))
    }

    /// The pinned anemnez-extension's protos, by file name: this package's own when it is anemnez-extension, else the
    /// dependency's, found by its manifest name through the plugin context, never by a checkout path.
    private func pinnedProtos(_ package: Package) throws -> [String: String]? {
        guard let found = find(package) else { return nil }
        let dir = found.directoryURL.appending(path: "crates/anemnez-extension/proto").appending(path: extensionProtoDir)
        var protos: [String: String] = [:]
        for url in try protoFiles(in: dir) {
            protos[url.lastPathComponent] = try String(contentsOf: url, encoding: .utf8)
        }
        return protos
    }

    /// The `.proto` files directly in `dir`, by name, listed through opendir(3) and readdir(3). Never through
    /// FileManager.contentsOfDirectory: in SwiftPM's plugin sandbox on macOS 27.2 it looks up a CarbonCore FileID
    /// service that is never refused and hangs at 0% CPU (O, 12-15, on MB14-M3: two Ergon sweeps timed out at 900 s).
    private func protoFiles(in dir: URL) throws -> [URL] {
        guard let stream = opendir(dir.path) else {
            throw Refused("protos-unread: \(dir.path): \(String(cString: strerror(errno)))")
        }
        defer { closedir(stream) }
        var found: [URL] = []
        while let entry = readdir(stream) {
            let name = withUnsafePointer(to: entry.pointee.d_name) {
                $0.withMemoryRebound(to: CChar.self, capacity: MemoryLayout.size(ofValue: entry.pointee.d_name)) {
                    String(cString: $0)
                }
            }
            if name.hasSuffix(".proto") { found.append(dir.appending(path: name)) }
        }
        return found.sorted { $0.lastPathComponent < $1.lastPathComponent }
    }

    private func find(_ package: Package) -> Package? {
        if package.displayName == "AnemnezExtension" { return package }
        for dependency in package.dependencies {
            if let found = find(dependency.package) { return found }
        }
        return nil
    }
}

struct Refused: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}
