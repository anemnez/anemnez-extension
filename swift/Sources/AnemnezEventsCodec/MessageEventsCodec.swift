// The Events wire for a face (AnemnezEvents' EventsCodec), read and written by hydramq-message's own codec: the Rust one,
// released as HydramqMessage.xcframework (D m/33118). This maps the codec's JSON onto the link's values and decides
// nothing of the link's: which answer is a refusal, which is unclear, and which says the cursor's events are gone.

import AnemnezEvents
import Foundation
import HydramqMessageSwift

/// hydramq-message's codec, over one log of a producer's Events face.
public struct MessageEventsCodec: EventsCodec {
    /// The log a Latest read asks for; empty for the face's single log.
    private let log: String
    /// The most events one watch frame carries.
    private let max: UInt32

    /// `log` names the one log to read: a face that serves several refuses a Latest that names none
    /// (`latest-needs-its-log`). Left empty, it is the face's single log, and the reply names it.
    public init(log: String = "", max: UInt32 = 64) {
        self.log = log
        self.max = max
    }

    public func latestRequest(prefix: String) throws(EventsFailure) -> Data {
        try Self.made(Codec.latestRequest(log: log, prefix: prefix))
    }

    public func latestReply(_ reply: Data) throws(EventsFailure) -> (events: [WatchedEvent], asOf: Position) {
        let json = try Self.object(try Self.made(Codec.eventsLatestReplyJSON(reply)))
        let asOf = try Self.position(json, "as_of")
        // A latest reply says no event's own offset, only that each is below `as_of`: each carries the highest it can
        // have, and the link takes a latest reply whole, judging none of it by offset.
        let below = asOf.offset == 0 ? 0 : asOf.offset - 1
        return (try Self.events(json, offset: below), asOf)
    }

    public func watchRequest(from: Position, beat: Duration) throws(EventsFailure) -> Data {
        let (seconds, attoseconds) = beat.components
        let ms = UInt64(clamping: seconds * 1_000 + attoseconds / 1_000_000_000_000_000)
        return try Self.made(Codec.watchRequest(log: from.log, offset: from.offset, max: max, beatMs: ms))
    }

    public func frame(_ bytes: Data) throws(EventsFailure) -> Frame {
        let answer: String
        switch Codec.eventsReplyJSON(bytes) {
        case let .success(text): answer = text
        case let .failure(refusal):
            // What the log trimmed is lost to this cursor for good, so the same cursor would be refused forever: it's
            // read as a compaction is, each subject's latest again by value.
            if let trimmed = Self.trimmed(refusal) { return .compacted(floor: trimmed) }
            throw Self.failure(refusal)
        }
        let json = try Self.object(answer)
        switch json["answer"] as? String {
        case "beat": return .beat(next: try Self.position(json, "next"))
        case "events": return .events(try Self.events(json, offset: nil), next: try Self.position(json, "next"))
        case "compacted": return .compacted(floor: try Self.position(json, "floor"))
        case "renew": return .renew(next: try Self.position(json, "next"))
        case let other: throw .refused("\(Self.unread): an answer this build doesn't know: \(other ?? "none")")
        }
    }

    // MARK: The codec's answers

    /// The codec answered JSON this build can't read: a newer codec's shape, never the caller's bytes.
    static let unread = "events-answer-unread"

    /// The codec's refusals that say the answer isn't known, not that it's no: tried again soon, by the link's backoff.
    private static let notKnown: Set<String> = ["unclear", "busy"]

    private static func made<T>(_ answer: Result<T, CodecRefusal>) throws(EventsFailure) -> T {
        switch answer {
        case let .success(value): return value
        case let .failure(refusal): throw failure(refusal)
        }
    }

    /// A refusal as the link reads it, by the codec's name for it: `<name>: <why>`.
    private static func failure(_ refusal: CodecRefusal) -> EventsFailure {
        switch refusal {
        case let .refused(words):
            guard let said = try? object(words), let name = said["refused"] as? String else { return .refused(words) }
            let text = "\(name): \(said["why"] as? String ?? "")"
            return notKnown.contains(name) ? .unclear(text) : .refused(text)
        case let .panicked(words): return .refused(words)
        case let .unknown(status, words): return .refused("\(unread): status \(status): \(words)")
        }
    }

    /// Where a trimmed log still holds events from, when that's the refusal.
    private static func trimmed(_ refusal: CodecRefusal) -> Position? {
        guard case let .refused(words) = refusal, let said = try? object(words), said["refused"] as? String == "trimmed"
        else { return nil }
        return try? position(said, "to")
    }

    private static func object(_ text: String) throws(EventsFailure) -> [String: Any] {
        guard let json = try? JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any] else {
            throw .refused("\(unread): not a JSON object")
        }
        return json
    }

    private static func position(_ json: [String: Any], _ key: String) throws(EventsFailure) -> Position {
        guard let log = json["log"] as? String, let offset = json[key] as? UInt64 else {
            throw .refused("\(unread): no log, or no \(key)")
        }
        return Position(log: log, offset: offset)
    }

    /// The answer's events, in order: each at its own offset, or at `offset` when the answer says none.
    private static func events(_ json: [String: Any], offset: UInt64?) throws(EventsFailure) -> [WatchedEvent] {
        guard let list = json["events"] as? [[String: Any]] else { throw .refused("\(unread): no events") }
        var events: [WatchedEvent] = []
        for event in list {
            guard let at = event["offset"] as? UInt64 ?? offset,
                let subject = event["subject"] as? String, let kind = event["kind"] as? String
            else { throw .refused("\(unread): an event without its offset, subject or kind") }
            events.append(WatchedEvent(offset: at, subject: subject, kind: kind, body: body(event["body"])))
        }
        return events
    }

    /// The body as the codec said it, empty when the event has none. One the codec couldn't decode says so in its own
    /// `undecoded`, for the consumer to judge: it never refuses the events beside it.
    private static func body(_ value: Any?) -> String {
        guard let value, !(value is NSNull),
            let data = try? JSONSerialization.data(withJSONObject: value, options: [.fragmentsAllowed, .sortedKeys, .withoutEscapingSlashes])
        else { return "" }
        return String(decoding: data, as: UTF8.self)
    }
}
