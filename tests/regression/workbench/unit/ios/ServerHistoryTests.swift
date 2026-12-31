import Synchronization
import XCTest
@testable import PuppyOne

private final class HistorySource: ServerHistoryFeedProtocol {
    private let read: @MainActor @Sendable () async -> PersonalHistoryUpdate?
    private let stopped = Mutex(false)
    var didStop: Bool { stopped.withLock { $0 } }

    init(_ read: @escaping @MainActor @Sendable () async -> PersonalHistoryUpdate?) {
        self.read = read
    }

    func nextHistory() async throws -> PersonalHistoryUpdate? { await read() }
    func stopHistory() { stopped.withLock { $0 = true } }
}

@MainActor
final class ServerHistoryTests: XCTestCase {
    private let grants = ["a": "one", "b": "two"]
    private let page = PersonalHistoryPage(projects: [], historyOnly: [], rows: [], complete: true)

    func testTemporaryFailureKeepsDataAndDenialOnlyClearsItsOwnGrant() async {
        let history = ServerHistory()
        var changes = [
            PersonalHistoryUpdate(folder: "a", admission: "one", change: .available(page: page),
                                  loading: true, issue: nil),
            PersonalHistoryUpdate(folder: "b", admission: "two", change: .unavailable,
                                  loading: false, issue: "Try later"),
            PersonalHistoryUpdate(folder: "b", admission: "two", change: .denied,
                                  loading: false, issue: "Denied")
        ][...]
        let source = HistorySource { changes.popFirst() }
        var log: [String] = []
        await history.follow(grants: grants, open: { source }, current: { true }) { folder, value in
            log.append("\(folder) \(value == nil ? "removed" : "kept")")
        }
        XCTAssertEqual(log, ["a kept", "b removed"])
        XCTAssertEqual(history.failure, "Denied")
        XCTAssertFalse(history.loading)
        XCTAssertTrue(source.didStop)
    }

    func testSupersededFeedCannotApplyItsLastBufferedDenial() async {
        let history = ServerHistory()
        let last = PersonalHistoryUpdate(folder: "a", admission: "one", change: .denied,
                                         loading: false, issue: "Old denial")
        let next = HistorySource { nil }
        let old = HistorySource { [grants] in
            await history.follow(grants: grants, open: { next }, current: { true }) { _, _ in XCTFail() }
            return last
        }
        await history.follow(grants: grants, open: { old }, current: { true }) { _, _ in XCTFail() }
        XCTAssertTrue(old.didStop && next.didStop)
        XCTAssertNil(history.failure)
    }

    func testChangedAdmissionAndWorkspaceShutdownDiscardBufferedRows() async {
        let history = ServerHistory()
        let last = PersonalHistoryUpdate(folder: "a", admission: "old", change: .available(page: page),
                                         loading: false, issue: nil)
        let revoked = HistorySource { last }
        await history.follow(grants: grants, open: { revoked }, current: { true }) { _, _ in XCTFail() }
        let closing = HistorySource {
            history.stop()
            return last
        }
        await history.follow(grants: ["a": "old"], open: { closing }, current: { true }) { _, _ in XCTFail() }
        XCTAssertTrue(revoked.didStop && closing.didStop)
        XCTAssertNil(history.failure)
    }
}
