import XCTest

/// A computer's page: sideways swipes only move between computers. The one way back to Home is the
/// button at the top left; no swipe, pull or pinch leaves the page, however it lands.
@MainActor
final class ComputerPageNavigationUITests: XCTestCase {
    private var app: XCUIApplication!

    override func setUp() async throws {
        continueAfterFailure = false
        app = XCUIApplication()
        launch()
    }

    private func launch(failingCreateWith reason: String? = nil) {
        app.terminate()
        app.launchArguments = ["-PuppyOneSampleData"]
        app.launchEnvironment["PuppyOneCreateFails"] = reason ?? ""
        app.launch()
        // iOS sometimes starts the app ahead of time (prewarming), without the launch arguments, so it opens
        // on Sign In instead of the sample computers; launch it again.
        for _ in 0..<3 where !app.navigationBars["Computers"].waitForExistence(timeout: 10) {
            app.terminate()
            app.launch()
        }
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

    /// The real-life case: page through a few computers first, then overshoot the first one. Moving between
    /// computers must not hand the stack its swipe-back again.
    func testAfterPagingNoSwipeLeavesEither() {
        openComputer("bondi", named: "Bondi")

        drag(from: CGVector(dx: 0.15, dy: 0.55), to: CGVector(dx: 0.9, dy: 0.55))
        assertStillOn("To-Do-List", after: "A swipe right from Bondi")
        drag(from: CGVector(dx: 0.15, dy: 0.55), to: CGVector(dx: 0.9, dy: 0.55))
        assertStillOn("ThinkPad", after: "A swipe right from To-Do-List")

        drag(from: CGVector(dx: 0.15, dy: 0.55), to: CGVector(dx: 0.9, dy: 0.55))
        assertStillOn("ThinkPad", after: "A swipe right past the first computer, after paging")
        drag(from: CGVector(dx: 0.005, dy: 0.5), to: CGVector(dx: 0.9, dy: 0.5))
        assertStillOn("ThinkPad", after: "A swipe in from the left edge, after paging")
        drag(from: CGVector(dx: 0.5, dy: 0.3), to: CGVector(dx: 0.5, dy: 0.95))
        assertStillOn("ThinkPad", after: "A pull down, after paging")
    }

    /// A chat opened from a computer swipes back to that computer, as any page does; then the computer is
    /// locked again.
    func testAChatSwipesBackToItsComputer() {
        openComputer("mac", named: "ThinkPad")
        let row = app.buttons["chat-c4"]
        XCTAssertTrue(row.waitForExistence(timeout: 5), "No row for the chat on ThinkPad")
        row.tap()
        settle()
        XCTAssertFalse(app.navigationBars["ThinkPad"].exists, "The chat did not open")

        drag(from: CGVector(dx: 0.005, dy: 0.5), to: CGVector(dx: 0.9, dy: 0.5))
        assertStillOn("ThinkPad", after: "A swipe back from the chat")

        drag(from: CGVector(dx: 0.005, dy: 0.5), to: CGVector(dx: 0.9, dy: 0.5))
        assertStillOn("ThinkPad", after: "A swipe in from the left edge, back from a chat")
        drag(from: CGVector(dx: 0.2, dy: 0.55), to: CGVector(dx: 0.95, dy: 0.55))
        assertStillOn("ThinkPad", after: "A sideways swipe, back from a chat")
    }

    /// Past the last computer: one button, no choices. It makes the computer showing on the stand and turns
    /// the pager to its page.
    func testPastTheLastComputerWaitsANewCloudComputer() {
        let get = openNewComputerPage()
        XCTAssertEqual(get.label, "Get a Cloud Computer")

        get.tap()
        attach("new computer, filling in", after: 0.7)
        XCTAssertTrue(waitOnScreen(app.buttons.matching(identifier: "explore"), timeout: 10),
                      "The new computer's page did not open")
        XCTAssertFalse(app.navigationBars["New Cloud Computer"].exists, "Still on New Cloud Computer")
        XCTAssertFalse(home.exists, "Getting a computer went back to Home")
    }

    /// When the cloud says no, the page says why on its second line; Try Again tries the same computer.
    /// With no room left on the plan, the button rests.
    func testANewComputerTheCloudWontMakeSaysWhy() {
        let unreachable = "Can't reach PuppyOne Cloud. Check your connection and try again."
        launch(failingCreateWith: unreachable)
        var get = openNewComputerPage()
        get.tap()
        XCTAssertTrue(app.staticTexts[unreachable].waitForExistence(timeout: 5), "The reason did not show")
        XCTAssertTrue(app.buttons["Try Again"].waitForExistence(timeout: 3), "No Try Again")
        attach("new computer, failed")

        let noRoom = "Your plan has no room for another cloud computer."
        launch(failingCreateWith: noRoom)
        get = openNewComputerPage()
        get.tap()
        XCTAssertTrue(app.staticTexts[noRoom].waitForExistence(timeout: 5), "The reason did not show")
        XCTAssertFalse(get.isEnabled, "With no room left the button should rest")
        attach("new computer, no room")
    }

    /// One Explore button opens the computer: its files, its screen beside them, and its settings at the
    /// top right, with History inside Settings.
    func testExploreOpensFilesAndScreenWithSettingsTopRight() {
        openComputer("todo", named: "To-Do-List")
        onScreen(app.buttons.matching(identifier: "explore")).tap()

        let settings = app.buttons["computer-settings"]
        XCTAssertTrue(settings.waitForExistence(timeout: 5), "Explore did not open the computer")
        let any = app.descendants(matching: .any)
        XCTAssertTrue(any["tab-Files"].waitForExistence(timeout: 3), "No Files tab")
        XCTAssertTrue(any["tab-Screen"].exists, "No Screen tab")
        XCTAssertFalse(any["tab-Settings"].exists, "Settings is still a tab")

        settings.tap()
        XCTAssertTrue(app.navigationBars["Settings"].waitForExistence(timeout: 5), "The top-right button did not open Settings")
        XCTAssertTrue(app.descendants(matching: .any)["computer-history"].waitForExistence(timeout: 3),
                      "No History in Settings")
    }

    func testTheHomeButtonGoesBackToHome() {
        openComputer("mac", named: "ThinkPad")
        app.buttons["home"].tap()
        XCTAssertTrue(home.waitForExistence(timeout: 5), "The Home button did not go back to Home")
    }

    // MARK: - Helpers

    /// Swipes past the last computer (Studio) to the new-computer page; returns its button.
    private func openNewComputerPage() -> XCUIElement {
        openComputer("studio", named: "Studio")
        drag(from: CGVector(dx: 0.85, dy: 0.55), to: CGVector(dx: 0.1, dy: 0.55))
        let get = app.buttons["new-cloud-computer"]
        XCTAssertTrue(get.waitForExistence(timeout: 3), "No place for a new cloud computer after the last one")
        XCTAssertFalse(home.exists, "A swipe left from the last computer went back to Home")
        return get
    }

    /// Waits until one of `query` is wholly on screen (the pager keeps its neighbours' buttons alive too).
    private func waitOnScreen(_ query: XCUIElementQuery, timeout: TimeInterval) -> Bool {
        let screen = app.windows.firstMatch.frame
        let end = Date().addingTimeInterval(timeout)
        while Date() < end {
            if query.allElementsBoundByIndex.contains(where: { screen.contains($0.frame) }) { return true }
            RunLoop.current.run(until: Date().addingTimeInterval(0.25))
        }
        return false
    }

    /// Keeps a picture of the screen with the test's results.
    private func attach(_ name: String, after delay: TimeInterval = 0) {
        if delay > 0 { RunLoop.current.run(until: Date().addingTimeInterval(delay)) }
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }

    private var home: XCUIElement { app.navigationBars["Computers"] }

    /// The one on screen: the pager keeps the computers beside this one alive, each with its own buttons
    /// (and XCTest calls those hittable too).
    private func onScreen(_ query: XCUIElementQuery, file: StaticString = #filePath, line: UInt = #line) -> XCUIElement {
        let screen = app.windows.firstMatch.frame
        let found = query.allElementsBoundByIndex.first { screen.contains($0.frame) }
        XCTAssertNotNil(found, "Nothing on screen for \(query)", file: file, line: line)
        return found ?? query.firstMatch
    }

    private func openComputer(_ id: String, named name: String) {
        XCTAssertTrue(home.waitForExistence(timeout: 15), "Home never appeared")
        let tile = app.buttons["computer-\(id)"]
        XCTAssertTrue(tile.waitForExistence(timeout: 5), "No tile for \(name) on Home")
        tile.tap()
        XCTAssertTrue(app.navigationBars[name].waitForExistence(timeout: 5), "\(name)'s page did not open")
        settle()
        XCTAssertTrue(showing(name), "Opened \(name) from Home, but the page shows another computer")
    }

    /// The page on screen is this computer's (its name is on screen), not only the title.
    private func showing(_ name: String) -> Bool {
        let screen = app.windows.firstMatch.frame
        return app.staticTexts.matching(NSPredicate(format: "label == %@", name)).allElementsBoundByIndex
            .contains { screen.contains($0.frame) }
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
        XCTAssertTrue(showing(name), "\(gesture): the title says \(name) but the page shows another computer",
                      file: file, line: line)
    }

    /// Lets a transition or a page snap finish before looking.
    private func settle() {
        _ = app.wait(for: .runningForeground, timeout: 1)
        Thread.sleep(forTimeInterval: 1.2)
    }
}
