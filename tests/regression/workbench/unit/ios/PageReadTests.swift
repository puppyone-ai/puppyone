import XCTest
@testable import PuppyOne

@MainActor
final class PageReadTests: XCTestCase {
    func testDuplicatePagingCannotSkipAPageOrClearAReadableList() async throws {
        let page = PageRead<String, [Int]>()
        XCTAssertNil(page.load("project", more: true) { _ in
            XCTFail()
            return []
        })
        let first = try XCTUnwrap(page.load("project") { _ in [1] })
        XCTAssertNil(page.load("project") { _ in
            XCTFail()
            return []
        })
        await first.value
        let failure = try XCTUnwrap(page.load("project", more: true) { _ in throw MobileError.Failed(reason: "retry") })
        XCTAssertNil(page.load("project", more: true) { _ in
            XCTFail()
            return []
        })
        await failure.value
        XCTAssertEqual(page.value, [1])
        XCTAssertEqual(page.problem, "retry")
        let retry = try XCTUnwrap(page.load("project", more: true) { _ in [1, 2] })
        await retry.value
        XCTAssertEqual(page.value, [1, 2])
        XCTAssertNil(page.problem)
        XCTAssertFalse(page.loading)
    }

    func testOldWorkerIgnoresCancellationAndReturnsAfterNewAdmission() async throws {
        let page = PageRead<String, String>()
        var release: CheckedContinuation<String, Never>?
        let stale = try XCTUnwrap(page.load("first") { _ in
            await withCheckedContinuation { release = $0 }
        })
        for _ in 0..<100 where release == nil { await Task.yield() }
        let pending = try XCTUnwrap(release)
        let replacement = try XCTUnwrap(page.load("next") { _ in "fresh" })
        await replacement.value
        pending.resume(returning: "stale")
        await stale.value
        XCTAssertEqual(page.key, "next")
        XCTAssertEqual(page.value, "fresh")
        XCTAssertNil(page.problem)
    }

    func testClearingBeforeDispatchDropsSelectionAndSkipsWork() async throws {
        let page = PageRead<String, String>()
        let task = try XCTUnwrap(page.load("old") { _ in
            XCTFail("withdrawn read")
            return "unexpected"
        })
        page.clear()
        await task.value
        XCTAssertNil(page.key)
        XCTAssertNil(page.value)
        XCTAssertNil(page.problem)
        XCTAssertFalse(page.loading)
    }
}
