import notify
import XCTest

/// The chat as the board draws it (artifact/ade-mobile/computer-page-own-style/chat-v1): what you send rises to
/// the top and the answer grows under it without moving the page; the turn's one line opens every step; the
/// Agent's ask docks where the composer was; a long press on an answer opens Copy, Select Text, Retry, Share.
@MainActor
final class ChatUITests: XCTestCase {
    private var app: XCUIApplication!

    override func setUp() async throws {
        continueAfterFailure = false
        app = XCUIApplication()
        app.launchArguments = ["-PuppyOneSampleData"]
        app.launch()
        // iOS sometimes starts the app ahead of time without the launch arguments (Sign In); launch it again.
        for _ in 0..<3 {
            if app.navigationBars["Computers"].waitForExistence(timeout: 10) { break }
            app.terminate()
            app.launch()
        }
    }

    func testStartingAndReplyingKeepTheSameComposerGeometry() {
        openComputer("todo")
        let starter = composerFrames(leading: "agent-menu", input: "starter-composer")
        attach("Start on computer")
        let menu = app.buttons["agent-menu"]
        menu.tap()
        XCTAssertTrue(app.buttons["Codex"].waitForExistence(timeout: 5))
        attach("Codex in picker")
        app.buttons["Codex"].tap()
        XCTAssertTrue(menu.wait(for: \.label, toEqual: "Codex", timeout: 5))
        attach("Codex brand in composer")
        XCTAssertEqual(menu.frame.midX, starter.leading.midX, accuracy: 1)
        app.buttons["chat-c1"].tap()
        XCTAssertTrue(app.buttons["chat-title"].waitForExistence(timeout: 5))
        let reply = composerFrames(leading: "Attach", input: "composer")
        attach("Reply in chat")
        XCTAssertLessThan(reply.field.maxY, app.buttons["tab-Chats"].frame.minY)
        // Both composers sit above the computer's tabs.
        XCTAssertEqual(starter.leading.midX, reply.leading.midX, accuracy: 1)
        XCTAssertEqual(starter.field.minX, reply.field.minX, accuracy: 1)
        XCTAssertEqual(starter.send.midX, reply.send.midX, accuracy: 1)

        let field = app.descendants(matching: .any)["composer"]
        field.tap()
        let draft = "First line\nSecond line"
        field.typeText(draft)
        // Send becomes enabled on the first character. The simulator can still be
        // delivering keystrokes and laying out the second line when typeText returns.
        let deadline = Date().addingTimeInterval(5)
        while Date() < deadline, (field.value as? String) != draft || field.frame.height <= reply.field.height {
            RunLoop.current.run(until: Date().addingTimeInterval(0.1))
        }
        XCTAssertEqual(field.value as? String, draft)
        let send = app.buttons["Send"]
        XCTAssertTrue(send.isEnabled)
        XCTAssertGreaterThan(field.frame.height, reply.field.height)
        XCTAssertEqual(app.buttons["Attach"].frame.midY, send.frame.midY, accuracy: 1)
        XCTAssertEqual(send.frame.midX, reply.send.midX, accuracy: 1)
        attach("Multiline draft")
    }

    func testWhatYouSendRisesToTheTopAndTheAnswerGrowsUnderIt() {
        openChat("c1", on: "todo")
        let text = "再看一下哪些文件超过 1 MB"
        let field = app.descendants(matching: .any)["composer"]
        XCTAssertTrue(field.waitForExistence(timeout: 5), "No composer")
        field.tap()
        field.typeText(text)
        app.buttons["Send"].tap()

        let mine = app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", "You: \(text)")).firstMatch
        XCTAssertTrue(mine.waitForExistence(timeout: 3), "What you sent did not show")
        // The keyboard goes down, then what you sent rises to the top.
        Thread.sleep(forTimeInterval: 1.6)
        attach("1 sent")
        let top = mine.frame.minY
        XCTAssertLessThan(top, 260, "What you sent did not rise to the top (at \(top))")

        let answer = app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "收到")).firstMatch
        XCTAssertTrue(answer.waitForExistence(timeout: 12), "The answer never came")
        attach("2 answered", after: 1)
        XCTAssertEqual(mine.frame.minY, top, accuracy: 2, "The page moved while the answer came in")
        XCTAssertFalse(app.buttons["new-reply"].exists, "New reply showed for an answer already on screen")
        XCTAssertTrue(answer.frame.minY > mine.frame.maxY, "The answer is not under what you sent")
    }

    /// A computer set up before Agents ran on it: what you send shows at once, the chat says it is waking the
    /// computer and then connecting, and when the Host never comes it says why under your words, with Retry.
    func testASendShowsAtOnceSaysWhatItWaitsForAndWhyItFailed() {
        app.terminate()
        let advance = "ai.puppyone.sample.chat.\(UUID().uuidString)"
        app.launchEnvironment["PUPPYONE_SAMPLE_CHAT_STEP"] = advance
        app.launchArguments = ["-PuppyOneSampleData", "-PuppyOneSampleNoHost"]
        app.launch()
        XCTAssertTrue(app.navigationBars["Computers"].waitForExistence(timeout: 10))
        openChat("c1", on: "todo")
        let text = "整理一下 README"
        let field = app.descendants(matching: .any)["composer"]
        XCTAssertTrue(field.waitForExistence(timeout: 5), "No composer")
        field.tap()
        field.typeText(text)
        app.buttons["Send"].tap()

        let mine = app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", "You: \(text)")).firstMatch
        // Check prompt display first. Acknowledge each stage only after its screenshot.
        XCTAssertTrue(mine.exists || mine.waitForExistence(timeout: 1.5), "What you sent did not show at once")
        let waking = app.staticTexts.containing(NSPredicate(format: "label BEGINSWITH %@", "Waking")).firstMatch
        XCTAssertTrue(waking.exists || waking.waitForExistence(timeout: 2), "The chat does not say it is waking the computer")
        attach("1 waking")
        XCTAssertEqual(notify_post(advance), UInt32(NOTIFY_STATUS_OK))
        let connecting = app.staticTexts.containing(NSPredicate(format: "label BEGINSWITH %@", "Connecting to")).firstMatch
        XCTAssertTrue(connecting.exists || connecting.waitForExistence(timeout: 5), "The chat does not say it is connecting")
        attach("2 connecting")
        XCTAssertEqual(notify_post(advance), UInt32(NOTIFY_STATUS_OK))

        let why = app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "set up before Agents")).firstMatch
        XCTAssertTrue(why.waitForExistence(timeout: 6), "The failure is not shown")
        XCTAssertTrue(mine.exists, "What you sent went away when it failed")
        XCTAssertTrue(app.buttons["Retry"].exists, "No Retry under the failure")
        XCTAssertTrue(why.frame.minY > mine.frame.maxY, "The failure is not under what you sent")
        XCTAssertFalse(app.buttons["Stop"].exists, "The composer still offers Stop after the send failed")
        attach("3 failed", after: 0.4)
        app.buttons["Retry"].tap()
        XCTAssertTrue(waking.waitForExistence(timeout: 5), "Retry did not start a new attempt")
        XCTAssertTrue(mine.exists, "Retry lost the original message")
        XCTAssertFalse(why.exists)
        XCTAssertFalse(app.buttons["Retry"].exists)
    }

    func testTheTurnsLineOpensEveryStep() {
        openChat("c3", on: "mac")
        let line = app.buttons["work-line"].firstMatch
        XCTAssertTrue(line.waitForExistence(timeout: 5), "No work line")
        line.tap()
        let failed = app.staticTexts["failed"]
        XCTAssertTrue(failed.waitForExistence(timeout: 3), "The failed command is not marked")
        let output = app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "E0308")).firstMatch
        XCTAssertTrue(output.exists, "The failed command's output is not open")
        attach("steps open", after: 0.6)
    }

    func testTheAskDocksWhereTheComposerWas() {
        openChat("c3", on: "mac")
        let allow = app.buttons["approval-allow"]
        XCTAssertTrue(allow.waitForExistence(timeout: 12), "The ask never docked")
        XCTAssertFalse(app.descendants(matching: .any)["composer"].exists, "The composer shows beside the ask")
        XCTAssertTrue(app.buttons["approval-deny"].exists && app.buttons["approval-always"].exists)
        XCTAssertTrue(app.staticTexts["Waiting for you"].exists, "The chat does not say it waits")
        attach("1 ask")
        allow.tap()
        XCTAssertTrue(app.descendants(matching: .any)["composer"].waitForExistence(timeout: 5), "The composer did not come back")
        XCTAssertFalse(allow.exists, "The ask stayed after Allow")
        let done = app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "推上去了")).firstMatch
        XCTAssertTrue(done.waitForExistence(timeout: 12), "The Agent did not go on after Allow")
        attach("2 allowed", after: 1)
    }

    func testTheNewestAnswerCarriesCopyRetryShareAndLongPressOpensItsMenu() {
        openChat("c5", on: "mac")
        let answer = app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "范仲淹")).firstMatch
        XCTAssertTrue(answer.waitForExistence(timeout: 5), "No answer")
        for label in ["Copy", "Retry", "Share"] {
            XCTAssertTrue(app.buttons[label].exists, "No \(label) under the newest answer")
        }
        answer.press(forDuration: 1.0)
        let select = app.buttons["Select Text"]
        XCTAssertTrue(select.waitForExistence(timeout: 3), "Long press did not open the menu")
        attach("menu")
        select.tap()
        let sheet = app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "先天下之忧而忧")).firstMatch
        XCTAssertTrue(sheet.waitForExistence(timeout: 3), "Select Text did not show the answer")
        attach("select text", after: 0.6)
    }

    func testChatUsesOnlyTheSystemBackButtonAndReturnsToItsComputer() {
        openChat("c1", on: "todo")
        let bar = app.navigationBars.firstMatch
        XCTAssertFalse(bar.buttons["chat-back"].exists, "The computer icon must not duplicate Back")
        let back = bar.buttons.matching(NSPredicate(format: "label IN %@", ["To-Do-List", "Back"]))
        XCTAssertTrue(back.firstMatch.waitForExistence(timeout: 5))
        XCTAssertEqual(back.count, 1)
        XCTAssertTrue(app.buttons["tab-Chats"].isSelected)
        XCTAssertTrue(app.buttons["tab-Files"].isHittable)
        XCTAssertTrue(app.buttons["tab-Screen"].isHittable)
        attach("Single back button")
        back.firstMatch.tap()
        XCTAssertTrue(app.buttons["chat-c1"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["tab-Chats"].isSelected)
        XCTAssertTrue(app.navigationBars["To-Do-List"].exists)

        let row = app.buttons["chat-c1"]
        XCTAssertTrue(row.wait(for: \.isHittable, toEqual: true, timeout: 5))
        row.tap()
        XCTAssertTrue(app.buttons["chat-title"].wait(for: \.isHittable, toEqual: true, timeout: 5))
        let edge = app.coordinate(withNormalizedOffset: CGVector(dx: 0.015, dy: 0.5))
        let end = app.coordinate(withNormalizedOffset: CGVector(dx: 0.9, dy: 0.5))
        // Match ComputerPageNavigationUITests: let UIKit sample one edge pan over multiple frames.
        edge.press(forDuration: 0.05, thenDragTo: end, withVelocity: .slow, thenHoldForDuration: 0.3)
        XCTAssertTrue(row.waitForExistence(timeout: 5), "One edge swipe must return to the computer's chats")
        XCTAssertTrue(app.navigationBars["To-Do-List"].exists)
    }

    func testTheTitleOpensWhoWorksOnTheChat() {
        openChat("c2", on: "todo")
        app.buttons["chat-title"].tap()
        let claude = app.buttons["agent-claude"]
        XCTAssertTrue(claude.waitForExistence(timeout: 3), "The Agent sheet did not open")
        XCTAssertTrue(claude.isSelected, "The chat's Agent is not the chosen row")
        XCTAssertTrue(app.staticTexts["Model"].exists, "No model row")
        attach("agent picker", after: 0.6)
    }

    func testAChangedFileOpensItsChanges() {
        openChat("c2", on: "todo")
        let file = app.buttons.containing(NSPredicate(format: "label BEGINSWITH %@", "page.js")).firstMatch
        XCTAssertTrue(file.waitForExistence(timeout: 5), "No changed file under the answer")
        file.tap()
        XCTAssertTrue(app.buttons["Show in Files"].waitForExistence(timeout: 5), "The file's changes did not open")
        attach("diff", after: 0.6)
    }

    // MARK: helpers

    private func composerFrames(leading: String, input: String) -> (leading: CGRect, field: CGRect, send: CGRect) {
        let field = app.descendants(matching: .any)[input]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        let left = app.buttons[leading].frame
        let right = app.buttons["Send"].frame
        let screen = app.windows.firstMatch.frame
        for rect in [left, right] {
            XCTAssertGreaterThanOrEqual(rect.width, 44)
            XCTAssertGreaterThanOrEqual(rect.height, 44)
            XCTAssertEqual(rect.midY, field.frame.midY, accuracy: 1)
        }
        // The box: 18 pt from the edges, 3 pt inside it, 44 pt targets (v6).
        XCTAssertEqual(left.midX - screen.minX, 43, accuracy: 1)
        XCTAssertEqual(screen.maxX - right.midX, 43, accuracy: 1)
        XCTAssertEqual(field.frame.minX - screen.minX, 67, accuracy: 1)
        return (left, field.frame, right)
    }

    private func openComputer(_ computer: String) {
        let tile = app.buttons["computer-\(computer)"]
        XCTAssertTrue(tile.waitForExistence(timeout: 10), "No tile for \(computer) on Home")
        XCTAssertTrue(tile.wait(for: \.isHittable, toEqual: true, timeout: 5), "Cannot tap \(computer)")
        // Match the navigation tests' single short press on busy simulators.
        tile.press(forDuration: 0.12)
        XCTAssertTrue(app.buttons["tab-Chats"].waitForExistence(timeout: 5), "No Chats tab on \(computer)")
    }

    private func openChat(_ chat: String, on computer: String) {
        openComputer(computer)
        let screen = app.windows.firstMatch.frame
        let rows = app.buttons.matching(identifier: "chat-\(chat)")
        let end = Date().addingTimeInterval(5)
        while Date() < end, !rows.allElementsBoundByIndex.contains(where: { screen.contains($0.frame) }) {
            RunLoop.current.run(until: Date().addingTimeInterval(0.25))
        }
        guard let row = rows.allElementsBoundByIndex.first(where: { screen.contains($0.frame) }) else {
            return XCTFail("No row for \(chat) on \(computer)")
        }
        // A row can be on screen before it accepts gestures. Use the same
        // single short press as the computer tile, below the context-menu threshold.
        XCTAssertTrue(row.wait(for: \.isHittable, toEqual: true, timeout: 5), "Cannot tap \(chat) on \(computer)")
        row.press(forDuration: 0.12)
        XCTAssertTrue(app.buttons["chat-title"].waitForExistence(timeout: 5), "The chat did not open")
        Thread.sleep(forTimeInterval: 1)
    }

    /// Keeps a picture of the screen with the test's results.
    private func attach(_ name: String, after delay: TimeInterval = 0) {
        if delay > 0 { RunLoop.current.run(until: Date().addingTimeInterval(delay)) }
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }
}
