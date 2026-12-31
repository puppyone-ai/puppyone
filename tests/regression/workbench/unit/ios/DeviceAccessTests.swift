import XCTest
@testable import PuppyOne

@MainActor
final class DeviceAccessTests: XCTestCase {
    private var reads = 0
    private var removals = 0

    private func entry(current: Bool = false) -> AccessInstallation {
        let row = AccessRow(name: "Laptop", platform: "Mac", suffix: "001122", isCurrent: current)
        return AccessInstallation(row: row) { self.removals += 1 }
    }

    func testOnlyTheConfirmedRowFromTheCurrentListingCanRevoke() async throws {
        let access = DeviceAccess { [self] in
            reads += 1
            return [entry(current: true), entry()]
        }
        await access.show()?.value
        XCTAssertNil(access.confirm(access.rows[0]))
        let stale = try XCTUnwrap(access.rows.last)
        await access.refresh()?.value
        XCTAssertNil(access.confirm(stale))
        let row = try XCTUnwrap(access.rows.last)
        let removal = try XCTUnwrap(access.confirm(row))
        XCTAssertNil(access.confirm(row))
        XCTAssertNil(access.refresh())
        await removal.value
        XCTAssertEqual(reads, 3)
        XCTAssertEqual(removals, 1)
    }

    func testHideDuringConfirmedRemovalNeverResubmitsAndRechecksWhenVisible() async throws {
        var resume: CheckedContinuation<Void, Never>?
        let access = DeviceAccess { [self] in
            reads += 1
            if reads > 1 { return [] }
            let row = entry().row
            return [AccessInstallation(row: row) {
                self.removals += 1
                await withCheckedContinuation { resume = $0 }
            }]
        }
        await access.show()?.value
        let row = try XCTUnwrap(access.rows.first)
        let removal = try XCTUnwrap(access.confirm(row))
        for _ in 0..<100 where resume == nil { await Task.yield() }
        let pending = try XCTUnwrap(resume)
        access.hide()
        XCTAssertNil(access.show())
        XCTAssertTrue(access.busy)
        XCTAssertNil(access.confirm(row))
        pending.resume()
        await removal.value
        XCTAssertTrue(access.rows.isEmpty)
        XCTAssertEqual(removals, 1)
        XCTAssertEqual(reads, 2)
    }

    func testResetDropsLateReadsAndARevokeFailureCanOnlyRefresh() async throws {
        let access = DeviceAccess { [self] in
            let row = entry().row
            return [AccessInstallation(row: row) {
                self.removals += 1
                throw MobileError.Failed(reason: "unknown")
            }]
        }
        let before = try XCTUnwrap(access.show())
        access.reset()
        await before.value
        XCTAssertTrue(access.rows.isEmpty)
        await access.show()?.value
        let row = try XCTUnwrap(access.rows.first)
        await access.confirm(row)?.value
        XCTAssertEqual(access.problem, "unknown")
        XCTAssertTrue(access.rows.isEmpty)
        XCTAssertNil(access.confirm(row))
        await access.refresh()?.value
        XCTAssertEqual(removals, 1)
        XCTAssertNil(access.problem)
        access.hide()
        XCTAssertTrue(access.rows.isEmpty)
    }
}
