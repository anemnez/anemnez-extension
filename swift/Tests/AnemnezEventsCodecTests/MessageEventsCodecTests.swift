// The codec proven the consumer's way: a real producer's bytes (testdata/events-wire.json, which a Rust row holds to what
// hydramq-events serves) read through the released framework into the link's own values.

import AnemnezEvents
import AnemnezEventsCodec
import Foundation
import Testing

@Suite struct TheEventsWire {
    private let codec = MessageEventsCodec()
    private let log = "items/vector"

    private func served(_ key: String) throws -> Data {
        let file = URL(filePath: #filePath).deletingLastPathComponent().appending(path: "../../../testdata/events-wire.json")
        let vector = try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [String: Any])
        let hex = Array(try #require(vector[key] as? String).utf8)
        return Data(stride(from: 0, to: hex.count, by: 2).map { UInt8(String(decoding: hex[$0..<$0 + 2], as: UTF8.self), radix: 16)! })
    }

    /// The body's `at`, as a consumer reads it from the codec's JSON.
    private func at(_ event: WatchedEvent) -> Bool {
        event.body.contains("\"at\"")
    }

    @Test func aLatestReplyIsEachSubjectsLatestAndWhereTheWatchOpens() throws {
        let (events, asOf) = try codec.latestReply(served("latest_hex"))
        #expect(asOf == Position(log: log, offset: 120))
        #expect(events.map(\.subject) == ["book/K", "book/O"])
        #expect(events.allSatisfy { $0.kind == "moved" && $0.offset == 119 && at($0) }, "\(events)")
    }

    @Test func anEventsFrameCarriesEachEventAndWhereTheNextBegin() throws {
        guard case let .events(events, next) = try codec.frame(served("events_hex")) else {
            Issue.record("not events")
            return
        }
        #expect(next == Position(log: log, offset: 121))
        #expect(events.map(\.offset) == [120])
        #expect(events.first?.body.contains("42") == true, "\(events)")
    }

    @Test func aBeatAndACompactionAreReadByTheirNames() throws {
        #expect(try codec.frame(served("beat_hex")) == .beat(next: Position(log: log, offset: 121)))
        #expect(try codec.frame(served("compacted_hex")) == .compacted(floor: Position(log: log, offset: 200)))
    }

    /// A trimmed cursor would be refused forever, so it's read as a compaction: the link reads each latest again.
    @Test func aTrimmedCursorIsReadAgainByValueNeverRefusedForever() throws {
        #expect(try codec.frame(served("trimmed_hex")) == .compacted(floor: Position(log: log, offset: 300)))
    }

    @Test func aRefusalIsSaidByItsNameAndGarbageNeverCrashes() throws {
        for bytes in [try served("foreign_hex"), Data([0xFF, 0x00, 0x13])] {
            do {
                let frame = try codec.frame(bytes)
                Issue.record("read as \(frame)")
            } catch let .refused(why) {
                #expect(why.contains(": ") && !why.hasPrefix("{"), "\(why)")
            }
        }
    }

    /// A face of several logs refuses a Latest that names none, so a codec given its log asks by that name, and one given
    /// none asks for the face's single log.
    @Test func aLatestRequestNamesTheLogItsCodecWasGiven() throws {
        let name = Data(log.utf8)
        #expect(try MessageEventsCodec(log: log).latestRequest(prefix: "book/").range(of: name) != nil)
        #expect(try codec.latestRequest(prefix: "book/").range(of: name) == nil)
    }

    /// The requests encode, a sub-second beat included.
    @Test func theRequestsEncode() throws {
        #expect(try !codec.latestRequest(prefix: "book/").isEmpty)
        let from = Position(log: log, offset: 120)
        let (ten, half) = (try codec.watchRequest(from: from, beat: .seconds(10)), try codec.watchRequest(from: from, beat: .milliseconds(500)))
        #expect(!ten.isEmpty && ten != half)
    }
}
