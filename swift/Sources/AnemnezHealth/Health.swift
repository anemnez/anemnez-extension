// A product's Health, read from Swift (CONTRACT.md `#health-is-state-with-parts`; APP_FORM.md §2 row 2; M,
// 2026-12-01): the one API every product serves on its API plane, so a face's first screen can show something true
// before it knows anything of its product. Reads only.
//
// - Each Get is bounded on a clock handed in, inside the face's re-read period, so a read never overlaps the next
//   (rule 4). The call's own transport bound is inside that one: nested, inner shorter. At the bound the read returns
//   at once and the Get is cancelled, never waited for, so the bound never rests on the transport ending a cancelled
//   call (M). A row proves it over a real Unix socket whose server never answers.
// - A read its own face cancels (a window closed) says cancelled, and changes nothing shown: a product is never logged
//   silent for it.
// - No answer is Unclear, with when it was last read, never "not serving", and never the last answer shown as
//   current (rule 5; HealthShown).
// - A state this build doesn't know reads Unknown by its number, never Serving.
// - The face hands in its GRPCClient, as it does to AnemnezEvents, dialled with AnemnezDial's Dial.unixSocket: this
//   package takes no dependency on the SDK's.

import GRPCCore
import Synchronization

/// A product's state, or a part's.
public enum HealthState: Equatable, Sendable {
    case starting, serving, degraded, failing, draining, drained
    /// None given (0), or a state this build doesn't know: by its number, never read as Serving.
    case unknown(Int)

    init(_ proto: Anemnez_Extension_V1_State) {
        switch proto {
        case .starting: self = .starting
        case .serving: self = .serving
        case .degraded: self = .degraded
        case .failing: self = .failing
        case .draining: self = .draining
        case .drained: self = .drained
        case .unknown: self = .unknown(0)
        case let .UNRECOGNIZED(number): self = .unknown(number)
        }
    }
}

/// One part of a product's Health.
public struct HealthPart: Equatable, Sendable {
    public let name: String
    public let state: HealthState
    public let detail: String
    /// When it entered this state, as the product says it (Unix ms).
    public let since: Int64

    public init(name: String, state: HealthState, detail: String, since: Int64) {
        self.name = name
        self.state = state
        self.detail = detail
        self.since = since
    }
}

/// A product's answer to Get, typed.
public struct HealthReply: Equatable, Sendable {
    public let state: HealthState
    public let parts: [HealthPart]
    public let detail: String
    /// The cursor it is true as of.
    public let asOf: String

    public init(state: HealthState, parts: [HealthPart], detail: String, asOf: String) {
        self.state = state
        self.parts = parts
        self.detail = detail
        self.asOf = asOf
    }

    init(_ proto: Anemnez_Extension_V1_HealthReply) {
        self.init(
            state: HealthState(proto.state),
            parts: proto.parts.map {
                HealthPart(name: $0.name, state: HealthState($0.state), detail: $0.detail, since: $0.since)
            },
            detail: proto.detail,
            asOf: proto.asOf
        )
    }
}

/// One read's outcome.
public enum HealthRead: Equatable, Sendable {
    case answered(HealthReply)
    /// The product said no, by name: it serves no Health (`health-unserved`), or refused this caller.
    case refused(String)
    /// No answer within the bound, or the call failed on its way: unclear, never "not serving".
    case unclear(String)
    /// The face cancelled the read itself: said so, and nothing shown changes.
    case cancelled
}

/// What a face shows of its product's Health, from each read in turn (pure).
public enum HealthShown: Equatable, Sendable {
    case unread
    /// The last answer, read at `at` on the face's clock.
    case current(HealthReply, at: Duration)
    /// The last read went unanswered: why, and when an answer was last had. The old answer is never shown as current.
    case unclear(why: String, lastRead: Duration?)
    case refused(String)

    /// When an answer was last had, if ever.
    public var lastRead: Duration? {
        switch self {
        case let .current(_, at): return at
        case let .unclear(_, lastRead): return lastRead
        case .unread, .refused: return nil
        }
    }

    /// Take `read`, done at `now`.
    public mutating func took(_ read: HealthRead, at now: Duration) {
        switch read {
        case let .answered(reply): self = .current(reply, at: now)
        case let .refused(why): self = .refused(why)
        case let .unclear(why): self = .unclear(why: why, lastRead: lastRead)
        case .cancelled: break
        }
    }
}

/// The refusal of a product that serves no Health, first in its message.
public let healthUnserved = "health-unserved"

/// Get over `client`, each bounded inside the face's re-read period.
public struct HealthReader<Transport: ClientTransport>: Sendable {
    private let health: Anemnez_Extension_V1_Health.Client<Transport>
    /// One Get's bound: three quarters of the period, so a read never overlaps the next.
    public let within: Duration

    public init(client: GRPCClient<Transport>, period: Duration) {
        health = Anemnez_Extension_V1_Health.Client(wrapping: client)
        within = period * 3 / 4
    }

    /// One Get, bounded on `clock`: its answer, its refusal, or Unclear past `within`.
    public func read<C: Clock<Duration>>(clock: C) async -> HealthRead {
        let health = health
        var options = CallOptions.defaults
        // The transport's own bound, inside the clock's: nested, inner shorter (rule 4).
        options.timeout = within * 9 / 10
        let asked = options
        let within = within
        let race = Race()
        return await withTaskCancellationHandler {
            await withCheckedContinuation { (done: CheckedContinuation<HealthRead, Never>) in
                race.start(
                    done,
                    call: Task {
                        do {
                            race.finish(.answered(HealthReply(
                                try await health.get(Anemnez_Extension_V1_HealthRequest(), options: asked))))
                        } catch let error as RPCError {
                            race.finish(Self.judged(error))
                        } catch {
                            race.finish(.unclear("Health/Get: \(error)"))
                        }
                    },
                    timer: Task {
                        // A sleep cut short by a cancel is the face's, or the call's win: never the bound.
                        guard (try? await clock.sleep(for: within)) != nil else { return }
                        race.finish(.unclear("Health/Get: no answer within \(within)"))
                    }
                )
            }
        } onCancel: {
            // The face cancelled the read itself: said so, never the product's silence.
            race.finish(.cancelled)
        }
    }

    /// What a gRPC refusal is (pure): no Health served, or a caller the product refused, by name with its own words
    /// first; every other code is a call that got no answer, unclear (rule 5), never a refusal.
    static func judged(_ error: RPCError) -> HealthRead {
        let said = error.message.isEmpty ? "" : "\(error.message) "
        switch error.code {
        case .unimplemented:
            return .refused("\(healthUnserved): \(said)(the product serves no Health)")
        case .permissionDenied, .unauthenticated:
            return .refused("\(said)(Health/Get refused: \(error.code))")
        default:
            // A code is a struct, not an enum: every code but the three above, and any later one, is no answer.
            return .unclear("Health/Get: \(error.code): \(error.message)")
        }
    }
}

/// One read's race: the call, the clock and the face's cancel, the first of them resuming it once, the others cancelled
/// and never awaited. A cancel before the race starts resumes it as soon as it does.
private final class Race: Sendable {
    private struct State {
        var done: CheckedContinuation<HealthRead, Never>?
        var result: HealthRead?
        var call: Task<Void, Never>?
        var timer: Task<Void, Never>?
    }

    private let state = Mutex(State())

    func start(_ done: CheckedContinuation<HealthRead, Never>, call: Task<Void, Never>, timer: Task<Void, Never>) {
        let settled: HealthRead? = state.withLock { s in
            s.call = call
            s.timer = timer
            if let result = s.result { return result }
            s.done = done
            return nil
        }
        if let settled {
            call.cancel()
            timer.cancel()
            done.resume(returning: settled)
        }
    }

    func finish(_ read: HealthRead) {
        let taken: (CheckedContinuation<HealthRead, Never>?, Task<Void, Never>?, Task<Void, Never>?)? = state.withLock { s in
            guard s.result == nil else { return nil }
            s.result = read
            defer { s.done = nil }
            return (s.done, s.call, s.timer)
        }
        guard let (done, call, timer) = taken else { return }
        call?.cancel()
        timer?.cancel()
        done?.resume(returning: read)
    }
}
