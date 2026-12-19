// swift-tools-version: 6.0
import PackageDescription

// The contract's Swift client (ERGON-UI.md §4a; M m/33097, m/33149): AnemnezEvents, the Swift sibling of
// anemnez-extension-client, which every face takes to read a product's Events face. It's at the repo root because
// SwiftPM takes a git dependency only from a root Package.swift; the sources stay in swift/, and Cargo ignores this
// file. Its protos are links to the crate's own, never copies. The events' own bytes decode through the Rust codec
// (hydramq-message-ffi, A's) as an xcframework, never a second codec (D m/33118).
let package = Package(
    name: "AnemnezExtension",
    // grpc-swift 2 is available from macOS 15, iOS 18 and visionOS 2: every face's platform.
    platforms: [.macOS(.v15), .iOS(.v18), .visionOS(.v2)],
    products: [
        .library(name: "AnemnezEvents", targets: ["AnemnezEvents"]),
        // The Events wire read and written by the Rust codec itself (D m/33118), for AnemnezEvents' LinkHost. Its own
        // product, so a face that never watches carries no codec.
        .library(name: "AnemnezEventsCodec", targets: ["AnemnezEventsCodec"]),
        // A product's Health, read from a face: its first screen, before it knows anything of its product (APP_FORM.md
        // §2 row 2).
        .library(name: "AnemnezHealth", targets: ["AnemnezHealth"]),
        // What every face shows a person the same way, Markdown first (CONTRACT.md §4b). Its own product, so a face that
        // shows none builds no Markdown engine.
        .library(name: "AnemnezViews", targets: ["AnemnezViews"]),
        // A face's own protos import the extension's (options.proto): grpc-swift-protobuf's generator sees only the
        // target's own directory, so this writes them there from the pinned anemnez-extension, the one writer
        // (ergon:M/swift-protos-plugin; W m/83888).
        .plugin(name: "AnemnezProtos", targets: ["AnemnezProtos"]),
    ],
    dependencies: [
        // The same pins as anemnez-service's Swift package, so a face resolves one copy of each.
        .package(url: "https://github.com/grpc/grpc-swift-2.git", exact: "2.4.4"),
        .package(url: "https://github.com/grpc/grpc-swift-nio-transport.git", exact: "2.12.0"),
        .package(url: "https://github.com/grpc/grpc-swift-protobuf.git", exact: "2.5.0"),
        .package(url: "https://github.com/apple/swift-protobuf.git", exact: "1.39.0"),
        // hydramq-message's codec as hydramq-server releases it, an xcframework carried in git with its safe wrapper.
        .package(url: "ssh://git@github.com/anemnez/hydramq-message-swift.git", revision: "27ed192af4a5f4483f4ceacc96ea4f24d6ea469a"),
        // The house's one Swift test clock (rule 3; M m/33939), for the host's rows only, at ergon's pin.
        .package(url: "ssh://git@github.com/anemnez/anemnez-clock.git", revision: "208671ed52c8"),
        // The Markdown engine (MIT), AnemnezViews' alone: no type of it is in that target's API, so it can be replaced.
        .package(url: "https://github.com/gonzalezreal/textual.git", exact: "0.5.0"),
    ],
    targets: [
        .target(
            name: "AnemnezEvents",
            dependencies: [
                .product(name: "GRPCCore", package: "grpc-swift-2"),
                .product(name: "GRPCNIOTransportHTTP2", package: "grpc-swift-nio-transport"),
                .product(name: "GRPCProtobuf", package: "grpc-swift-protobuf"),
                .product(name: "SwiftProtobuf", package: "swift-protobuf"),
            ],
            path: "swift/Sources/AnemnezEvents",
            plugins: [
                .plugin(name: "GRPCProtobufGenerator", package: "grpc-swift-protobuf"),
            ]
        ),
        .target(
            name: "AnemnezEventsCodec",
            dependencies: [
                "AnemnezEvents",
                .product(name: "HydramqMessageSwift", package: "hydramq-message-swift"),
            ],
            path: "swift/Sources/AnemnezEventsCodec"
        ),
        .target(
            name: "AnemnezHealth",
            dependencies: [
                // FirstOf, the one bounded first-of on a handed clock (M m/79230): Get's bound rides it.
                .product(name: "AnemnezClock", package: "anemnez-clock"),
                .product(name: "GRPCCore", package: "grpc-swift-2"),
                .product(name: "GRPCProtobuf", package: "grpc-swift-protobuf"),
                .product(name: "SwiftProtobuf", package: "swift-protobuf"),
            ],
            path: "swift/Sources/AnemnezHealth",
            plugins: [
                .plugin(name: "GRPCProtobufGenerator", package: "grpc-swift-protobuf"),
            ]
        ),
        .target(
            name: "AnemnezViews",
            dependencies: [.product(name: "Textual", package: "textual")],
            path: "swift/Sources/AnemnezViews"
        ),
        .testTarget(
            name: "AnemnezViewsTests",
            dependencies: ["AnemnezViews"],
            path: "swift/Tests/AnemnezViewsTests"
        ),
        // What anemnez-protos writes, pure: its rows run here, and the plugin links the same file.
        .target(name: "AnemnezProtosCore", path: "swift/Sources/AnemnezProtosCore"),
        .plugin(
            name: "AnemnezProtos",
            capability: .command(
                intent: .custom(
                    verb: "anemnez-protos",
                    description: "Write the anemnez-extension protos this package's protos import beside them; --check refuses a stale copy"
                ),
                permissions: [.writeToPackageDirectory(reason: "It writes the extension's protos beside the target's own.")]
            ),
            path: "Plugins/AnemnezProtos"
        ),
        .testTarget(
            name: "AnemnezProtosCoreTests",
            dependencies: ["AnemnezProtosCore"],
            path: "swift/Tests/AnemnezProtosCoreTests"
        ),
        .testTarget(
            name: "AnemnezHealthTests",
            dependencies: [
                "AnemnezHealth",
                .product(name: "GRPCInProcessTransport", package: "grpc-swift-2"),
                // A real Unix socket, as a face dials: the bound proven over the transport a face uses (M).
                .product(name: "GRPCNIOTransportHTTP2", package: "grpc-swift-nio-transport"),
                .product(name: "AnemnezClockTesting", package: "anemnez-clock"),
            ],
            path: "swift/Tests/AnemnezHealthTests"
        ),
        .testTarget(
            name: "AnemnezEventsTests",
            dependencies: ["AnemnezEvents", .product(name: "AnemnezClockTesting", package: "anemnez-clock")],
            path: "swift/Tests/AnemnezEventsTests"
        ),
        .testTarget(
            name: "AnemnezEventsCodecTests",
            dependencies: ["AnemnezEventsCodec"],
            path: "swift/Tests/AnemnezEventsCodecTests"
        ),
    ]
)
