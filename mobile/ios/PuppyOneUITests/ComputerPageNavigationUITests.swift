import XCTest

/// A computer's page: sideways swipes only move between computers. The one way back to Home is the
/// button at the top left; no swipe, pull or pinch leaves the page, however it lands.
@MainActor
final class ComputerPageNavigationUITests: XCTestCase {
    private var app: XCUIApplication!

    override func setUp() async throws {
        continueAfterFailure = false
        app = XCUIApplication()
        app.launchArguments = ["-PuppyOneSampleData"]
        app.launch()
    }

    func testNoSwipePullOrPinchLeavesTheFirstComputer() {
        openComputer("mac", named: "ThinkPad")

        drag(from: CGVector(dx: 0.005, dy: 0.5), to: CGVector(dx: 0.9, dy: 0.5))
        assertStillOn("ThinkPad", after: "A swipe in from the left edge")

        drag(from: CGVector(dx: 0.2, dy: 0.55), to: CGVector(dx: 0.95, dy: 0.55))
        assertStillOn("ThinkPad", after: "A sideways swipe past the first computer")

        drag(from: CGVector(dx: 0.5, dy: 0.3), to: CGVector(dx: 0.5, dy: 0.95))
        assertStillOn("ThinkPad", after: "A pull down")

        app.pinch(withScale: 0.3, velocity: -3)
        assertStillOn("ThinkPad", after: "A pinch")
    }

    func testSidewaysSwipesMoveBetweenComputers() {
        openComputer("todo", named: "To-Do-List")

        drag(from: CGVector(dx: 0.15, dy: 0.55), to: CGVector(dx: 0.9, dy: 0.55))
        assertStillOn("ThinkPad", after: "A swipe right from To-Do-List")

        drag(from: CGVector(dx: 0.85, dy: 0.55), to: CGVector(dx: 0.1, dy: 0.55))
        assertStillOn("To-Do-List", after: "A swipe left from ThinkPad")
    }

    func testPastTheLastComputerWaitsANewCloudComputer() {
        openComputer("studio", named: "Studio")

        drag(from: CGVector(dx: 0.85, dy: 0.55), to: CGVector(dx: 0.1, dy: 0.55))
        let add = app.buttons["new-cloud-computer"]
        XCTAssertTrue(add.waitForExistence(timeout: 3), "No place for a new cloud computer after the last one")
        XCTAssertFalse(home.exists, "A swipe left from the last computer went back to Home")

        add.tap()
        XCTAssertTrue(app.buttons["Create"].waitForExistence(timeout: 5), "Tapping it did not open New Cloud Computer")
    }

    func testTheHomeButtonGoesBackToHome() {
        openComputer("mac", named: "ThinkPad")
        app.buttons["home"].tap()
        XCTAssertTrue(home.waitForExistence(timeout: 5), "The Home button did not go back to Home")
    }

    // MARK: - Helpers

    private var home: XCUIElement { app.navigationBars["Computers"] }

    private func openComputer(_ id: String, named name: String) {
        XCTAssertTrue(home.waitForExistence(timeout: 15), "Home never appeared")
        let tile = app.buttons["computer-\(id)"]
        XCTAssertTrue(tile.waitForExistence(timeout: 5), "No tile for \(name) on Home")
        tile.tap()
        XCTAssertTrue(app.navigationBars[name].waitForExistence(timeout: 5), "\(name)'s page did not open")
        settle()
    }

    private func drag(from start: CGVector, to end: CGVector) {
        let a = app.coordinate(withNormalizedOffset: start)
        let b = app.coordinate(withNormalizedOffset: end)
        a.press(forDuration: 0.05, thenDragTo: b, withVelocity: .fast, thenHoldForDuration: 0)
    }

    private func assertStillOn(_ name: String, after gesture: String,
                               file: StaticString = #filePath, line: UInt = #line) {
        settle()
        XCTAssertFalse(home.exists, "\(gesture) went back to Home", file: file, line: line)
        XCTAssertTrue(app.navigationBars[name].waitForExistence(timeout: 3),
                      "\(gesture) did not end on \(name)'s page", file: file, line: line)
    }

    /// Lets a transition or a page snap finish before looking.
    private func settle() {
        _ = app.wait(for: .runningForeground, timeout: 1)
        Thread.sleep(forTimeInterval: 1.2)
    }
}
