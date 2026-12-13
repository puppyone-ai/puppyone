import XCTest

/// End-to-end UI smoke tests on the sample backend:
/// launch -> computers grid -> open a computer -> chat list -> open a chat -> send a message and receive a reply.
@MainActor
final class SmokeTests: XCTestCase {
    private var app: XCUIApplication!

    override func setUp() async throws {
        continueAfterFailure = false
        app = XCUIApplication()
        app.launchArguments = ["-PuppyOneSampleData"]
        app.launch()
        // iOS sometimes prewarms the app without launch arguments (opening on Sign In instead of
        // sample computers); relaunch up to 3 times until Computers appears.
        for _ in 0..<3 where !app.navigationBars["Computers"].waitForExistence(timeout: 10) {
            app.terminate()
            app.launch()
        }
    }

    func testLaunchComputerGridOpenComputerChatListOpenChatAndSendMessage() {
        // 1. Launch lands on the computers grid with sample computers visible.
        XCTAssertTrue(app.navigationBars["Computers"].waitForExistence(timeout: 15), "Home never appeared")
        let todoTile = app.buttons["computer-todo"]
        XCTAssertTrue(todoTile.waitForExistence(timeout: 5), "To-Do-List tile missing on Home")
        XCTAssertTrue(app.buttons["computer-mac"].exists, "ThinkPad tile missing on Home")

        // 2. Tap a computer to open its page and verify its chat list.
        todoTile.tap()
        XCTAssertTrue(app.navigationBars["To-Do-List"].waitForExistence(timeout: 5), "To-Do-List page did not open")
        settle()

        let existingChat = app.buttons["chat-c1"]
        XCTAssertTrue(existingChat.waitForExistence(timeout: 5), "Chat list row chat-c1 missing on To-Do-List")

        // 3. Open an existing idle chat from the computer's chat list.
        existingChat.tap()
        let titleButton = app.buttons["chat-title"]
        XCTAssertTrue(titleButton.waitForExistence(timeout: 5), "Chat screen did not open")
        XCTAssertFalse(app.navigationBars["To-Do-List"].exists, "Still showing computer page after tapping chat")

        // 4. Type a message into the composer and send it via the sample backend.
        let prompt = "Smoke hello from iOS"
        let input = findComposerInput()
        XCTAssertTrue(input.waitForExistence(timeout: 5), "Composer input field not found")
        input.tap()
        input.typeText(prompt)

        let sendButton = app.buttons["Send"]
        XCTAssertTrue(sendButton.waitForExistence(timeout: 5), "Send button not found")
        XCTAssertTrue(sendButton.isEnabled, "Send button stayed disabled after typing")
        sendButton.tap()

        // 5. Verify both the sent prompt and the sample backend's reply render in the transcript.
        let sentBubble = app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", prompt)).firstMatch
        XCTAssertTrue(sentBubble.waitForExistence(timeout: 8), "Sent message did not appear in chat")

        let replyPredicate = NSPredicate(format: "label CONTAINS %@", "收到：「\(prompt)」")
        let replyText = app.staticTexts.matching(replyPredicate).firstMatch
        XCTAssertTrue(replyText.waitForExistence(timeout: 15), "Sample backend reply did not appear")
    }

    // MARK: - Helpers

    private func findComposerInput() -> XCUIElement {
        let labeledTextView = app.textViews["Send a message"]
        if labeledTextView.exists {
            return labeledTextView
        }
        let labeledTextField = app.textFields["Send a message"]
        if labeledTextField.exists {
            return labeledTextField
        }
        let anyTextView = app.textViews.firstMatch
        if anyTextView.waitForExistence(timeout: 2) {
            return anyTextView
        }
        return app.textFields.firstMatch
    }

    private func settle() {
        _ = app.wait(for: .runningForeground, timeout: 1)
        Thread.sleep(forTimeInterval: 1.0)
    }
}
