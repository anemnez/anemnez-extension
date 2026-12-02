// AnemnezHealth's rows on a scripted server, in-process (M's terms, 2026-12-01): each Get bounded on a handed clock,
// no answer Unclear with when it was last read, an unknown state Unknown by its number, detail and since kept.

import AnemnezClockTesting
import Darwin
import Foundation
import GRPCCore
import GRPCInProcessTransport
import GRPCNIOTransportHTTP2
import Synchronization
import Testing

@testable import AnemnezHealth

/// A Health server answering `reply`, or, when `hang`, not answering until the row lets it go (or 25 s of wall time,
/// past the rows' 20 s guard, so a red run's server shutdown never waits for ever).
private final class Scripted: Anemnez_Extension_V1_Health.SimpleServiceProtocol, Sendable {
    let reply: Anemnez_Extension_V1_HealthReply
    let hang: Bool
    /// Each held Get's wake, resumed once: by the row's release, or by the fallback, whichever comes first.
    private let state = Mutex<(released: Bool, held: [CheckedContinuation<Void, Never>])>((false, []))

    init(reply: Anemnez_Extension_V1_HealthReply, hang: Bool) {
        self.reply = reply
        self.hang = hang
    }

    func get(
        request: Anemnez_Extension_V1_HealthRequest, context: ServerContext
    ) async throws -> Anemnez_Extension_V1_HealthReply {
        if hang {
            let fallback = Task { [weak self] in
                try? await ContinuousClock().sleep(for: .seconds(25))
                self?.letGo()
            }
            await withCheckedContinuation { (wake: CheckedContinuation<Void, Never>) in
                // One lock for the flag and the list, so a release between them can't be missed.
                let now = state.withLock { state in
                    if !state.released { state.held.append(wake) }
                    return state.released
                }
                if now { wake.resume() }
            }
            fallback.cancel()
        }
        return reply
    }

    /// Let every held Get answer, once its row has what it waited for.
    func letGo() {
        let wakes = state.withLock { state in
            state.released = true
            defer { state.held = [] }
            return state.held
        }
        wakes.forEach { $0.resume() }
    }
}

/// `work` with a client of an in-process server holding `services`.
private func served(
    _ services: [any RegistrableRPCService],
    _ work: @escaping @Sendable (GRPCClient<InProcessTransport.Client>) async -> Void
) async throws {
    let inProcess = InProcessTransport()
    try await withGRPCServer(transport: inProcess.server, services: services) { _ in
        try await withGRPCClient(transport: inProcess.client) { client in
            await work(client)
        }
    }
}

/// The rows' hang guard: whichever comes first, the work or 20 s of wall time, through one continuation resumed once.
/// So a red bound is a failure in seconds, never a hang.
private func guarded<T: Sendable>(_ what: String, _ work: @escaping @Sendable () async -> T) async -> T? {
    let once = Mutex(false)
    let got: T? = await withCheckedContinuation { (done: CheckedContinuation<T?, Never>) in
        let finish = { @Sendable (r: T?) in
            if once.withLock({ (fired: inout Bool) -> Bool in defer { fired = true }; return !fired }) {
                done.resume(returning: r)
            }
        }
        Task { finish(await work()) }
        Task {
            try? await ContinuousClock().sleep(for: .seconds(20))
            finish(nil)
        }
    }
    if got == nil { Issue.record("the row's hang guard: \(what)") }
    return got
}

private func reply(state: Anemnez_Extension_V1_State, parts: [Anemnez_Extension_V1_Part] = []) -> Anemnez_Extension_V1_HealthReply {
    var reply = Anemnez_Extension_V1_HealthReply()
    reply.state = state
    reply.parts = parts
    reply.detail = "the store is behind by 3"
    reply.asOf = "c-41"
    return reply
}

@Suite struct HealthRows {
    /// An answer is typed: its state, its parts with their detail and since, its detail and cursor. A part's state
    /// this build doesn't know reads Unknown by its number.
    @Test func anAnswerIsTypedAndKeepsDetailAndSince() async throws {
        var part = Anemnez_Extension_V1_Part()
        part.name = "store"
        part.state = .UNRECOGNIZED(99)
        part.detail = "compacting"
        part.since = 1_796_000_000_000
        try await served([Scripted(reply: reply(state: .degraded, parts: [part]), hang: false)]) { client in
            let read = await HealthReader(client: client, period: .seconds(4)).read(clock: ContinuousClock())
            let expected = HealthReply(
                state: .degraded,
                parts: [HealthPart(name: "store", state: .unknown(99), detail: "compacting", since: 1_796_000_000_000)],
                detail: "the store is behind by 3",
                asOf: "c-41"
            )
            #expect(read == .answered(expected))
        }
    }

    /// A product state this build doesn't know, or none, reads Unknown by its number, never Serving.
    @Test func anUnknownStateIsUnknownByItsNumber() async throws {
        for (state, number) in [(Anemnez_Extension_V1_State.UNRECOGNIZED(42), 42), (.unknown, 0)] {
            try await served([Scripted(reply: reply(state: state), hang: false)]) { client in
                let read = await HealthReader(client: client, period: .seconds(4)).read(clock: ContinuousClock())
                guard case let .answered(answer) = read else {
                    Issue.record("answered: \(read)")
                    return
                }
                #expect(answer.state == .unknown(number))
            }
        }
    }

    /// A product that serves no Health is refused by name, never unclear.
    @Test func noHealthServedIsRefusedByName() async throws {
        try await served([]) { client in
            let read = await HealthReader(client: client, period: .seconds(4)).read(clock: ContinuousClock())
            guard case let .refused(why) = read else {
                Issue.record("refused: \(read)")
                return
            }
            #expect(why.hasPrefix(healthUnserved), "\(why)")
        }
    }

    /// M: a read whose own task is cancelled says cancelled, never "no answer within". Red with the cancel read as the
    /// bound.
    @Test func aReadItsFaceCancelsSaysCancelled() async throws {
        let scripted = Scripted(reply: reply(state: .serving), hang: true)
        defer { scripted.letGo() }
        try await served([scripted]) { client in
            defer { scripted.letGo() }
            let clock = ManualClock()
            let reader = HealthReader(client: client, period: .seconds(4))
            let reading = Task { await reader.read(clock: clock) }
            guard await guarded("the read's bound parked", { await clock.parked(1) }) != nil else {
                reading.cancel()
                return
            }
            reading.cancel()
            guard let read = await guarded("the cancelled read returned", { await reading.value }) else { return }
            #expect(read == .cancelled)
        }
    }

    /// A Get that's never answered is Unclear at its bound on the handed clock, three quarters of the period: never a
    /// hang. Red with the read unbounded.
    @Test func anUnansweredGetIsUnclearAtItsBound() async throws {
        let scripted = Scripted(reply: reply(state: .serving), hang: true)
        defer { scripted.letGo() }
        try await served([scripted]) { client in
            defer { scripted.letGo() }
            let clock = ManualClock()
            let reader = HealthReader(client: client, period: .seconds(4))
            #expect(reader.within == .seconds(3), "inside the period")
            let reading = Task { await reader.read(clock: clock) }
            guard await guarded("the read's bound parked on the handed clock", { await clock.parked(1) }) != nil else {
                reading.cancel()
                return
            }
            _ = clock.advance(by: reader.within)
            guard let read = await guarded("the read answered at its bound", { await reading.value }) else {
                reading.cancel()
                return
            }
            guard case let .unclear(why) = read else {
                Issue.record("unclear at the bound: \(read)")
                return
            }
            #expect(why.contains("no answer within"), "\(why)")
        }
    }
}

/// M, review of b229b24b2eb1: judged() keeps "no" apart from "no answer". Only no Health served and a refused caller
/// are refused, each with the product's own words first; every other code is unclear (rule 5), never a refusal. Red
/// with any code moved to the other side.
@Suite struct JudgedRows {
    @Test func everyCodeToItsSide() {
        let refused: [RPCError.Code] = [.unimplemented, .permissionDenied, .unauthenticated]
        let unclear: [RPCError.Code] = [
            .cancelled, .unknown, .invalidArgument, .deadlineExceeded, .notFound, .alreadyExists, .resourceExhausted,
            .failedPrecondition, .aborted, .outOfRange, .internalError, .unavailable, .dataLoss,
        ]
        for code in refused {
            let read = HealthReader<InProcessTransport.Client>.judged(RPCError(code: code, message: "not for lane:K"))
            guard case let .refused(why) = read else {
                Issue.record("\(code) is a refusal: \(read)")
                continue
            }
            let first = code == .unimplemented ? "\(healthUnserved): not for lane:K" : "not for lane:K"
            #expect(why.hasPrefix(first), "\(code): the product's own words first: \(why)")
        }
        for code in unclear {
            let read = HealthReader<InProcessTransport.Client>.judged(RPCError(code: code, message: "x"))
            guard case .unclear = read else {
                Issue.record("\(code) is no answer, never a refusal: \(read)")
                continue
            }
        }
    }
}

@Suite struct ShownRows {
    /// No answer is Unclear with when it was last read: never the old answer shown as current, and never "not serving".
    /// M: a read its own face cancels changes nothing shown, and never reads as the product's silence.
    @Test func aCancelledReadChangesNothingShown() {
        var shown = HealthShown.unread
        let answer = HealthReply(state: .serving, parts: [], detail: "", asOf: "c-1")
        shown.took(.answered(answer), at: .seconds(10))
        shown.took(.cancelled, at: .seconds(12))
        #expect(shown == .current(answer, at: .seconds(10)))
    }

    @Test func noAnswerIsUnclearWithWhenItWasLastRead() {
        var shown = HealthShown.unread
        let answer = HealthReply(state: .serving, parts: [], detail: "", asOf: "c-1")
        shown.took(.answered(answer), at: .seconds(10))
        #expect(shown == .current(answer, at: .seconds(10)))
        shown.took(.unclear("no answer within 3 s"), at: .seconds(14))
        #expect(shown == .unclear(why: "no answer within 3 s", lastRead: .seconds(10)), "the old answer isn't current")
        shown.took(.unclear("again"), at: .seconds(18))
        #expect(shown.lastRead == .seconds(10), "when it was last read is kept")
        shown.took(.refused("\(healthUnserved): the product serves no Health"), at: .seconds(22))
        #expect(shown.lastRead == nil)
        var never = HealthShown.unread
        never.took(.unclear("no answer"), at: .seconds(1))
        #expect(never == .unclear(why: "no answer", lastRead: nil))
    }
}

/// M, review of b229b24b2eb1: the bound rests on the transport ending a call on cancel, so it's proven over a real Unix
/// socket, as a face dials, whose listener never answers (not even HTTP/2's settings). The read is Unclear at its bound
/// on the handed clock, within the row's guard. Red with the clock's bound gone (a hang, caught by the guard).
@Suite struct SocketRows {
    @Test func aSilentSocketIsUnclearAtTheBound() async throws {
        let path = "/tmp/ah-\(getpid())-\(UInt32.random(in: 0...UInt32.max)).sock"
        let listener = socket(AF_UNIX, SOCK_STREAM, 0)
        try #require(listener >= 0)
        defer {
            close(listener)
            unlink(path)
        }
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        withUnsafeMutableBytes(of: &address.sun_path) { raw in
            for (i, byte) in path.utf8.enumerated() { raw[i] = byte }
        }
        let bound = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(listener, $0, socklen_t(MemoryLayout<sockaddr_un>.size)) }
        }
        try #require(bound == 0 && listen(listener, 8) == 0, "listening on \(path)")
        // The client's connections run in a task of their own, cancelled when the row ends: that closes them at once,
        // where a graceful shutdown would wait for ever on the call the silent socket never answers.
        // An authority of its own (standards swift/unix-dial-authority; K m/34218): without one, grpc-swift sends the
        // socket's path as HTTP/2's :authority, and a peer that checks it resets the stream (PROTOCOL_ERROR).
        let client = GRPCClient(
            transport: try .http2NIOPosix(
                target: .unixDomainSocket(path: path, authority: "localhost"),
                transportSecurity: .plaintext
            )
        )
        let connections = Task { try? await client.runConnections() }
        defer { connections.cancel() }
        do {
            let clock = ManualClock()
            let reader = HealthReader(client: client, period: .seconds(4))
            let reading = Task { await reader.read(clock: clock) }
            guard await guarded("the read's bound parked", { await clock.parked(1) }) != nil else {
                reading.cancel()
                return
            }
            _ = clock.advance(by: reader.within)
            guard let read = await guarded("the read answered at its bound over a real socket", { await reading.value })
            else {
                reading.cancel()
                return
            }
            guard case let .unclear(why) = read else {
                Issue.record("unclear at the bound: \(read)")
                return
            }
            #expect(why.contains("no answer within"), "\(why)")
        }
    }
}
