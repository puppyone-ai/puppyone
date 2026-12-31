import XCTest

/// Home, then a computer: its chats, files and screen as icon tabs at the bottom with one box above them that does
/// what the tab is for. Pull to refresh, tap the title to switch computers. Back goes up a folder before Home.
@MainActor
final class ComputerPageNavigationUITests: XCTestCase {
    private var app: XCUIApplication!

    override func setUp() async throws {
        continueAfterFailure = false
        app = XCUIApplication()
        launch()
    }

    private func launch(failingCreateWith reason: String? = nil, projectLimit: Bool = false) {
        app.terminate()
        app.launchArguments = ["-PuppyOneSampleData"]
        app.launchEnvironment["PuppyOneCreateFails"] = reason ?? ""
        app.launchEnvironment["PuppyOneCreateProblem"] = projectLimit ? "project-limit" : ""
        app.launchEnvironment["PUPPYONE_HOLD_SAMPLE_WORK"] = "1"
        if name.contains("testPullRefresh") { app.launchEnvironment["PUPPYONE_SAMPLE_FILE_UPDATES"] = "1" }
        if name.contains("testCachedFolder") {
            app.launchEnvironment["PUPPYONE_SAMPLE_SLOW_FOLDER"] = "1"
            app.launchEnvironment["PUPPYONE_SAMPLE_FILE_UPDATES"] = "1"
        }
        if name.contains("testFilesScroll") { app.launchEnvironment["PUPPYONE_SAMPLE_LONG_FOLDER"] = "1" }
        if name.contains("testReadingPositions") { app.launchEnvironment["PUPPYONE_SAMPLE_LONG_READING"] = "1" }
        if name.contains("testPersonalHistory") { app.launchEnvironment["PUPPYONE_SAMPLE_HOST_CHATS"] = "1" }
        if name.contains("testPersonalHistoryProject") { app.launchEnvironment["PUPPYONE_SAMPLE_PROJECTS"] = "1" }
        if name.contains("testPersonalHistoryRetry") { app.launchEnvironment["PUPPYONE_SAMPLE_HISTORY_RETRY"] = "1" }
        app.launch()
        // iOS sometimes starts the app ahead of time (prewarming), without the launch arguments, so it opens
        // on Sign In instead of the sample computers; launch it again.
        for _ in 0..<3 {
            if app.wait(for: .runningForeground, timeout: 10), home.waitForExistence(timeout: 10) { break }
            app.terminate()
            app.launch()
        }
    }

    func testBackAndASwipeFromTheLeftEdgeGoHome() {
        openComputer("todo", named: "To-Do-List")
        swipeFromLeftEdge()
        XCTAssertTrue(home.waitForExistence(timeout: 5), "A swipe in from the left edge did not go Home")

        openComputer("todo", named: "To-Do-List")
        goBack(from: "To-Do-List")
        XCTAssertTrue(home.waitForExistence(timeout: 5), "Back did not go Home")
    }

    func testTheBoxDoesWhatEachTabIsFor() {
        openComputer("todo", named: "To-Do-List")
        let any = app.descendants(matching: .any)
        XCTAssertTrue(app.buttons["tab-Chats"].isSelected, "A computer does not open on its chats")
        XCTAssertTrue(app.buttons["chat-c1"].exists, "No chats on the Chats tab")
        XCTAssertTrue(app.buttons["chats-folder"].exists, "No folder picker in the Chats top strip")
        XCTAssertTrue(any["starter-composer"].exists, "The box on Chats does not start a chat")
        let title = app.staticTexts["page-title-Chats"]
        XCTAssertEqual(title.label, "Chats")
        let anchor = title.frame
        attach("chats")

        let files = app.buttons["tab-Files"]
        XCTAssertTrue(files.wait(for: \.isHittable, toEqual: true, timeout: 5))
        files.tap()
        XCTAssertTrue(files.wait(for: \.isSelected, toEqual: true, timeout: 5))
        XCTAssertTrue(app.buttons["computer-history"].waitForExistence(timeout: 5), "No History at the top of Files")
        let filesTitle = app.staticTexts["page-title-Files"]
        XCTAssertEqual(filesTitle.frame.minX, anchor.minX, accuracy: 1)
        XCTAssertEqual(filesTitle.frame.midY, anchor.midY, accuracy: 1)
        XCTAssertTrue(app.buttons["file-README.md"].waitForExistence(timeout: 5))
        attach("files aligned")
        let search = any["files-search"]
        XCTAssertTrue(search.exists, "The box on Files does not search")
        XCTAssertFalse(any["starter-composer"].exists, "Files still has the new-chat box")
        XCTAssertLessThan(search.frame.maxY, app.buttons["tab-Files"].frame.minY, "The box is not above the tabs")
        search.tap()
        search.typeText(".md")
        XCTAssertTrue(any["files-found"].waitForExistence(timeout: 3), "Searching did not narrow the folder")
        XCTAssertFalse(app.buttons["Archived"].exists, "A folder that doesn't match is still listed")
        attach("files, searching")
        app.typeText("\n")

        app.buttons["tab-Screen"].tap()
        XCTAssertTrue(app.buttons["screen-input"].waitForExistence(timeout: 5), "The Screen tab shows no screen")
        XCTAssertTrue(app.buttons["screen-fullscreen"].exists, "No Full screen action in the Screen top strip")
        let screenTitle = app.staticTexts["page-title-Screen"]
        XCTAssertEqual(screenTitle.frame.minX, anchor.minX, accuracy: 1)
        XCTAssertEqual(screenTitle.frame.midY, anchor.midY, accuracy: 1)
        XCTAssertTrue(any["screen-box"].exists, "The box on Screen does not talk to the Agent")
        XCTAssertFalse(app.buttons["screen-keyboard"].exists)
        app.buttons["screen-input"].tap()
        XCTAssertTrue(app.buttons["screen-keyboard"].waitForExistence(timeout: 3), "Input must be enabled before typing")
        app.buttons["screen-input"].tap()
        XCTAssertFalse(app.buttons["screen-keyboard"].exists)
        attach("screen")

        // Your own computer: its chats and files; phones see cloud computers' screens only.
        goBack(from: "To-Do-List")
        openComputer("mac", named: "ThinkPad")
        XCTAssertTrue(app.buttons["tab-Files"].exists)
        XCTAssertFalse(app.buttons["tab-Screen"].exists, "Your own computer has a Screen tab")
    }

    func testRemoteCornerInPortraitAndFullScreen() {
        openComputer("todo", named: "To-Do-List")
        app.buttons["tab-Screen"].tap()
        let input = app.buttons["screen-input"]
        XCTAssertTrue(input.waitForExistence(timeout: 5))
        input.tap()
        let pad = app.descendants(matching: .any)["screen-trackpad"]
        XCTAssertTrue(pad.waitForExistence(timeout: 3))
        pad.swipeUp()
        pad.swipeRight()
        attach("Pointer at upper right")
        app.buttons["screen-fullscreen"].tap()
        // Rotation starts after presentation. The portrait view can still exist behind the cover.
        let hidden = pad.wait(for: \.isHittable, toEqual: false, timeout: 5)
        settle()
        attach("Full screen with pointer at upper right")
        XCTAssertGreaterThan(app.frame.width, app.frame.height)
        XCTAssertTrue(hidden)
    }

    func testScreenTrackpadAndKeyboardStayInsideComputerPage() {
        openComputer("todo", named: "To-Do-List")
        app.buttons["tab-Screen"].tap()
        XCTAssertTrue(app.buttons["screen-input"].waitForExistence(timeout: 5))
        app.buttons["screen-input"].tap()
        let any = app.descendants(matching: .any)
        let pad = any["screen-trackpad"]
        XCTAssertTrue(pad.waitForExistence(timeout: 3))
        XCTAssertFalse(any["screen-box"].exists)
        XCTAssertTrue(app.buttons["computer-settings"].exists)
        XCTAssertTrue(app.buttons["screen-left"].isHittable)
        XCTAssertTrue(app.buttons["screen-right"].isHittable)
        for tab in ["Chats", "Files", "Screen"] {
            XCTAssertTrue(app.buttons["tab-\(tab)"].isHittable)
        }
        attach("Screen with outside border and arrow")
        pad.swipeUp()
        app.buttons["screen-keyboard"].tap()
        let field = app.textFields["screen-text"]
        XCTAssertTrue(field.waitForExistence(timeout: 3))
        XCTAssertTrue(app.buttons["screen-return"].exists)
        field.typeText("draft")
        XCTAssertFalse(app.buttons["screen-return"].exists)
        XCTAssertTrue(app.buttons["screen-type"].exists)
        app.buttons["screen-hide-keyboard"].tap()
        XCTAssertTrue(pad.waitForExistence(timeout: 3))
        app.buttons["screen-keyboard"].tap()
        XCTAssertTrue(field.waitForExistence(timeout: 3))
        XCTAssertEqual(field.value as? String, "draft")
        app.buttons["screen-type"].tap()
        XCTAssertTrue(app.buttons["screen-return"].waitForExistence(timeout: 3))
        XCTAssertTrue(app.buttons["tab-Screen"].isSelected)
        app.buttons["tab-Files"].tap()
        app.buttons["tab-Screen"].tap()
        XCTAssertTrue(any["screen-box"].waitForExistence(timeout: 3))
        XCTAssertFalse(pad.exists)
    }

    /// The stream does not establish ownership: even a sole running session must be addressed explicitly.
    func testTheBoxOnScreenRequiresAChosenChat() {
        openComputer("todo", named: "To-Do-List")
        app.buttons["tab-Screen"].tap()
        let box = app.descendants(matching: .any)["screen-box"]
        XCTAssertTrue(box.waitForExistence(timeout: 5))
        app.buttons["screen-recipient"].tap()
        let recipient = app.buttons["recipient-c2"]
        XCTAssertTrue(recipient.waitForExistence(timeout: 3))
        recipient.tap()
        box.tap()
        box.typeText("Scroll to the chart")
        app.buttons["Send"].tap()
        XCTAssertTrue(app.descendants(matching: .any)["screen-message"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["screen-input"].exists, "Sending left the screen")
        app.buttons["screen-message"].tap()
        let message = app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", "You: Scroll to the chart")).firstMatch
        XCTAssertTrue(message.waitForExistence(timeout: 6))
    }

    func testSearchFindsAComputerAndFolderChoiceSurvivesTabSwitch() {
        let search = app.descendants(matching: .any)["home-search"]
        search.tap()
        search.typeText("to-do-list")
        let result = app.buttons["search-computer-todo"]
        XCTAssertTrue(result.waitForExistence(timeout: 5))
        result.tap()
        let folder = app.buttons["chats-folder"]
        XCTAssertTrue(folder.waitForExistence(timeout: 5))
        folder.tap()
        app.buttons["notes"].tap()
        app.buttons["tab-Files"].tap()
        app.buttons["tab-Chats"].tap()
        XCTAssertEqual(folder.label, "notes")
    }

    func testTheNameShowsTheOtherComputersAndSwitchingStaysOneStepFromHome() {
        openComputer("todo", named: "To-Do-List")
        app.buttons["tab-Files"].tap()
        app.buttons["computer-switch"].tap()
        let thinkPad = app.buttons["switch-mac"]
        XCTAssertTrue(thinkPad.waitForExistence(timeout: 3), "The ⌄ did not show the other computers")
        XCTAssertTrue(app.buttons["switch-bondi"].exists)
        attach("others")

        thinkPad.tap()
        XCTAssertTrue(app.navigationBars["ThinkPad"].waitForExistence(timeout: 5), "Did not switch to ThinkPad")
        settle()
        XCTAssertTrue(app.buttons["tab-Chats"].isSelected, "Switching did not land on the chats")
        goBack(from: "ThinkPad")
        XCTAssertTrue(home.waitForExistence(timeout: 5), "Back after switching did not go Home")
    }

    func testPullRefreshNeverTogglesTheComputerSwitcher() {
        openComputer("todo", named: "To-Do-List")
        let other = app.buttons["switch-bondi"]
        let incoming = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Incoming-"))
        for tab in ["Chats", "Files", "Screen"] {
            let button = app.buttons["tab-\(tab)"]
            if !button.isSelected { button.tap() }
            if tab == "Files" { XCTAssertTrue(app.buttons["Archived"].waitForExistence(timeout: 4)) }
            let before = incoming.count
            drag(from: CGVector(dx: 0.5, dy: 0.32), to: CGVector(dx: 0.5, dy: 0.8), slow: true)
            XCTAssertTrue(button.isSelected)
            XCTAssertFalse(other.exists, "Pulling down on \(tab) opened the switcher")
            if tab == "Files" {
                attach("Files after pull")
                XCTAssertEqual(incoming.count, before + 1, "Did not refresh the current folder exactly once")
            }
        }
        app.buttons["computer-switch"].tap()
        XCTAssertTrue(other.waitForExistence(timeout: 3))
        drag(from: CGVector(dx: 0.5, dy: 0.32), to: CGVector(dx: 0.5, dy: 0.8), slow: true)
        XCTAssertTrue(other.exists, "Pulling down closed the switcher")
        app.buttons["computer-switch"].tap()
        XCTAssertTrue(waitGone(other, timeout: 3))
    }

    func testPersonalHistoryAppearsOnEntryWithoutPickingASendFolder() {
        openComputer("device:pc", named: "Office PC")
        let rows = app.descendants(matching: .any)
        for folder in ["one", "two"] {
            XCTAssertTrue(rows["chat-device:pc:\(folder):same-id"].waitForExistence(timeout: 5))
        }
        // A host may also return chats removed from its sidebar. Keep one list with no mode switch.
        XCTAssertFalse(rows["personal-chat-list"].exists)
        XCTAssertFalse(app.segmentedControls["Chat list"].exists)
        XCTAssertFalse(app.buttons["History"].exists)
        XCTAssertFalse(rows["chat-device:pc:one:history-only"].exists)
        XCTAssertFalse(rows["chat-device:pc:read-only:same-id"].exists)
        XCTAssertFalse(app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Load chats")).firstMatch.exists)
        XCTAssertFalse(rows["history-retry"].exists)
        XCTAssertEqual(app.buttons["chats-folder"].label, "Choose folder")
        XCTAssertEqual(rows["chat-folder-one"].label, "One")
        XCTAssertEqual(rows["chat-folder-two"].label, "Two")
        attach("groups aligned")
    }

    func testPersonalHistoryProjectHeadingsUseTheChatsStripOnce() {
        openComputer("device:pc", named: "Office PC")
        let rows = app.descendants(matching: .any)
        let title = app.staticTexts["page-title-Chats"]
        let ios = app.staticTexts["chat-folder-one:ios"]
        let web = app.staticTexts["chat-folder-one:web"]
        XCTAssertTrue(web.waitForExistence(timeout: 5))
        XCTAssertEqual(title.label, "Chats")
        XCTAssertEqual(ios.label, "PuppyOne iOS")
        XCTAssertEqual(web.label, "Website")
        XCTAssertFalse(rows["chat-folder-one:home"].exists)
        XCTAssertEqual(app.staticTexts.matching(NSPredicate(format: "label == %@", "Chats")).count, 1)
        for project in [ios, web] {
            XCTAssertEqual(project.frame.minX, title.frame.minX, accuracy: 1)
            XCTAssertEqual(project.frame.height, title.frame.height, accuracy: 1)
        }
        let steam = rows["chat-device:pc:one:steam"]
        let running = rows["chat-device:pc:one:running"]
        XCTAssertLessThan(title.frame.maxY, steam.frame.midY)
        XCTAssertLessThan(steam.frame.midY, running.frame.midY)
        XCTAssertLessThan(running.frame.midY, ios.frame.minY)
        XCTAssertLessThan(ios.frame.midY, web.frame.midY)
        XCTAssertFalse(rows["personal-chat-list"].exists)
        attach("Chat project headings")
    }

    func testPersonalHistoryRetryDisappearsAfterRecoveryWithoutDuplicatingRows() {
        openComputer("device:pc", named: "Office PC")
        let rows = app.descendants(matching: .any)
        let retry = app.buttons["history-retry"]
        XCTAssertTrue(retry.waitForExistence(timeout: 5))
        XCTAssertTrue(rows["chat-device:pc:one:same-id"].exists)
        XCTAssertFalse(rows["chat-device:pc:two:same-id"].exists)
        retry.tap()
        XCTAssertTrue(rows["chat-device:pc:two:same-id"].waitForExistence(timeout: 5))
        XCTAssertTrue(waitGone(retry, timeout: 3))
        XCTAssertEqual(rows.matching(identifier: "chat-device:pc:one:same-id").count, 1)
    }

    func testCachedFolderAppearsBeforeASlowRefreshAndPicksUpChanges() {
        openComputer("todo", named: "To-Do-List")
        let files = app.buttons["tab-Files"]
        let row = app.buttons["file-README.md"]
        let incoming = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Incoming-"))
        files.tap()
        XCTAssertTrue(row.waitForExistence(timeout: 9))
        let before = incoming.count
        app.buttons["tab-Chats"].tap()
        // The next listing has a new item and takes five seconds. No global refresh is needed.
        files.tap()
        XCTAssertTrue(row.waitForExistence(timeout: 1))
        XCTAssertEqual(incoming.count, before)
        attach("Cached folder during delayed refresh")
        XCTAssertTrue(incoming.element(boundBy: before).waitForExistence(timeout: 8))
        XCTAssertEqual(incoming.count, before + 1)
        attach("Refreshed folder")
    }

    func testReadingPositionsAreIndependentAcrossTabs() {
        openComputer("todo", named: "To-Do-List")
        app.buttons["chat-c1"].tap()
        XCTAssertTrue(app.buttons["chat-title"].waitForExistence(timeout: 5))
        settle()
        let bottom = CGVector(dx: 0.45, dy: 0.69)
        let top = CGVector(dx: 0.45, dy: 0.23)
        drag(from: top, to: bottom, slow: true)
        let answer = app.staticTexts["Section 33"]
        attach("Chat reading position")
        XCTAssertTrue(answer.isHittable)
        let chatY = answer.frame.midY
        app.buttons["tab-Files"].tap()
        app.buttons["file-README.md"].tap()
        XCTAssertTrue(app.buttons["file-edit-ai"].waitForExistence(timeout: 5))
        drag(from: bottom, to: top, slow: true)
        let paragraph = app.staticTexts["Section 15"]
        attach("File reading position")
        XCTAssertTrue(paragraph.isHittable)
        let fileY = paragraph.frame.midY
        for visit in 1...3 {
            app.buttons["tab-Chats"].tap()
            XCTAssertTrue(app.buttons["chat-title"].waitForExistence(timeout: 5))
            settle()
            if visit == 3 { attach("Chat position after switching") }
            XCTAssertEqual(answer.frame.midY, chatY, accuracy: 3, "Chat visit \(visit)")
            app.buttons["tab-Files"].tap()
            XCTAssertTrue(app.buttons["file-edit-ai"].waitForExistence(timeout: 5))
            settle()
            if visit == 3 { attach("File position after switching") }
            XCTAssertEqual(paragraph.frame.midY, fileY, accuracy: 3, "Files visit \(visit)")
        }
    }

    func testTabsResumeTheChatAndMarkdownUntilBackClosesEachDetail() {
        openComputer("todo", named: "To-Do-List")
        let chats = app.buttons["tab-Chats"]
        let files = app.buttons["tab-Files"]
        let chat = app.buttons["chat-c1"]
        let file = app.buttons["file-README.md"]
        let preview = app.buttons["file-edit-ai"]
        let reply = app.descendants(matching: .any)["composer"]
        chat.tap()
        XCTAssertTrue(reply.waitForExistence(timeout: 5))
        reply.tap()
        reply.typeText("Compare this section")
        files.tap()
        XCTAssertTrue(file.wait(for: \.isHittable, toEqual: true, timeout: 5))
        file.tap()
        XCTAssertTrue(preview.waitForExistence(timeout: 5))
        app.buttons["tab-Screen"].tap()
        XCTAssertTrue(app.buttons["screen-input"].waitForExistence(timeout: 5))
        for _ in 0..<2 {
            chats.tap()
            XCTAssertTrue(reply.waitForExistence(timeout: 5))
            XCTAssertEqual(reply.value as? String, "Compare this section")
            XCTAssertTrue(chats.isSelected)
            files.tap()
            XCTAssertTrue(preview.wait(for: \.isHittable, toEqual: true, timeout: 5))
            XCTAssertTrue(app.navigationBars["README.md"].exists)
            XCTAssertTrue(files.isSelected)
        }
        attach("Resumed Markdown")
        goBack(from: "README.md")
        XCTAssertTrue(file.waitForExistence(timeout: 5))
        chats.tap()
        XCTAssertTrue(reply.waitForExistence(timeout: 5))
        attach("Resumed chat with draft")
        goBack(from: nil)
        XCTAssertTrue(chat.waitForExistence(timeout: 5))
        files.tap()
        XCTAssertTrue(file.waitForExistence(timeout: 5))
        chats.tap()
        XCTAssertTrue(chat.waitForExistence(timeout: 5))
    }

    func testFilePreviewKeepsTheDockAndEditsInTheSameComputersDraft() {
        openComputer("todo", named: "To-Do-List")
        let input = app.descendants(matching: .any)["starter-composer"]
        input.tap()
        input.typeText("Keep this text")
        let files = app.buttons["tab-Files"]
        XCTAssertTrue(files.isHittable, "Typing covered the computer dock")
        XCTAssertLessThan(input.frame.maxY, files.frame.minY, "The dock covered the draft while typing")
        files.tap()
        let row = app.buttons["file-README.md"]
        XCTAssertTrue(row.wait(for: \.isHittable, toEqual: true, timeout: 5))
        row.tap()
        let edit = app.buttons["file-edit-ai"]
        XCTAssertTrue(edit.wait(for: \.isHittable, toEqual: true, timeout: 5))
        XCTAssertFalse(app.buttons["Ask About This File"].exists)
        XCTAssertTrue(files.isSelected)
        for tab in ["Chats", "Files", "Screen"] { XCTAssertTrue(app.buttons["tab-\(tab)"].isHittable) }
        XCTAssertGreaterThan(edit.frame.midX, app.frame.midX)
        XCTAssertLessThan(edit.frame.maxY, files.frame.minY)
        attach("File with dock")
        edit.tap()
        let chip = app.buttons["workspace-file-workspace/README.md"]
        XCTAssertTrue(chip.wait(for: \.isHittable, toEqual: true, timeout: 5))
        XCTAssertTrue(app.buttons["tab-Chats"].isSelected)
        XCTAssertTrue(app.buttons["chat-c1"].exists)
        XCTAssertFalse(app.navigationBars["Where it works"].exists)
        XCTAssertEqual(input.value as? String, "Keep this text")
        attach("File in Chats draft")
        files.tap()
        XCTAssertTrue(edit.waitForExistence(timeout: 5))
        XCTAssertTrue(app.navigationBars["README.md"].exists)
        app.buttons["tab-Screen"].tap()
        XCTAssertTrue(app.buttons["screen-input"].waitForExistence(timeout: 5))
        app.buttons["tab-Chats"].tap()
        XCTAssertTrue(chip.waitForExistence(timeout: 5))
        chip.tap()
        XCTAssertTrue(waitGone(chip, timeout: 3))
        XCTAssertEqual(input.value as? String, "Keep this text")
    }

    func testFolderActionFloatsAboveSearchAndKeepsTheFolder() {
        openComputer("todo", named: "To-Do-List")
        app.buttons["tab-Files"].tap()
        let edit = app.buttons["folder-edit-ai"]
        let search = app.descendants(matching: .any)["files-search"]
        XCTAssertTrue(edit.wait(for: \.isHittable, toEqual: true, timeout: 5))
        XCTAssertGreaterThan(edit.frame.minX, app.frame.midX)
        XCTAssertLessThan(edit.frame.maxY, search.frame.minY)
        attach("Folder with floating action")
        app.buttons["Archived"].tap()
        XCTAssertTrue(app.buttons["files-location"].wait(for: \.label, toEqual: "workspace / Archived", timeout: 4))
        edit.tap()
        let chip = app.buttons["workspace-file-workspace/Archived"]
        XCTAssertTrue(chip.waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["tab-Chats"].isSelected)
        app.buttons["tab-Files"].tap()
        XCTAssertTrue(app.buttons["files-location"].wait(for: \.label, toEqual: "workspace / Archived", timeout: 4))
        app.buttons["files-location"].tap()
        app.buttons["workspace"].tap()
        XCTAssertTrue(app.buttons["files-location"].wait(for: \.label, toEqual: "workspace", timeout: 4))
        XCTAssertTrue(app.buttons["Archived"].waitForExistence(timeout: 4))
        search.tap()
        search.typeText("x")
        XCTAssertTrue(waitGone(edit, timeout: 3))
        XCTAssertLessThan(search.frame.maxY, app.buttons["tab-Files"].frame.minY)
    }

    func testFilesScrollVerticallyInsideAFolderWithoutGoingBack() {
        openComputer("todo", named: "To-Do-List")
        app.buttons["tab-Files"].tap()
        let first = app.buttons["Folder 1"]
        XCTAssertTrue(first.wait(for: \.isHittable, toEqual: true, timeout: 5))
        drag(from: CGVector(dx: 0.46, dy: 0.69), to: CGVector(dx: 0.52, dy: 0.23), slow: true)
        XCTAssertFalse(first.isHittable, "The folder swipe stole vertical scrolling")
        XCTAssertTrue(app.buttons["Folder 14"].isHittable)
        app.buttons["tab-Chats"].tap()
        XCTAssertTrue(app.buttons["chat-c1"].waitForExistence(timeout: 5))
        app.buttons["tab-Files"].tap()
        XCTAssertTrue(app.buttons["Folder 14"].wait(for: \.isHittable, toEqual: true, timeout: 5))
        XCTAssertFalse(first.isHittable, "The folder jumped back to the top after a tab switch")
        XCTAssertTrue(app.buttons["files-up"].exists)
        drag(from: CGVector(dx: 0.5, dy: 0.22), to: CGVector(dx: 0.49, dy: 0.72), slow: true)
        XCTAssertTrue(first.wait(for: \.isHittable, toEqual: true, timeout: 4))
        drag(from: CGVector(dx: 0.48, dy: 0.68), to: CGVector(dx: 0.5, dy: 0.22))
        XCTAssertFalse(first.isHittable, "A fast vertical flick was swallowed")
        XCTAssertTrue(app.buttons["files-up"].exists)
    }

    func testFilesBackFromMiddleAndEdgeVisitsEveryParentBeforeHome() {
        openComputer("todo", named: "To-Do-List")
        app.buttons["tab-Files"].tap()
        let archived = app.buttons["Archived"]
        let up = app.buttons["files-up"]
        XCTAssertTrue(archived.waitForExistence(timeout: 4))
        archived.tap()
        XCTAssertTrue(app.buttons["files-location"].wait(for: \.label, toEqual: "workspace / Archived", timeout: 3))
        drag(from: CGVector(dx: 0.42, dy: 0.48), to: CGVector(dx: 0.95, dy: 0.48))
        XCTAssertTrue(archived.waitForExistence(timeout: 3), "Middle swipe skipped workspace")
        XCTAssertTrue(up.exists)
        swipeFromLeftEdge()
        XCTAssertTrue(app.buttons["notes"].waitForExistence(timeout: 3), "Edge swipe skipped the computer root")
        XCTAssertFalse(up.exists)
        app.buttons["workspace"].tap()
        XCTAssertTrue(up.waitForExistence(timeout: 3))
        up.tap()
        XCTAssertTrue(app.buttons["notes"].waitForExistence(timeout: 3))
        swipeFromLeftEdge()
        XCTAssertTrue(home.waitForExistence(timeout: 4))
    }

    func testWhatWaitsElsewhereIsBesideBackAndOnHome() {
        let ask = app.buttons["ask-c3"]
        XCTAssertTrue(ask.waitForExistence(timeout: 5), "Home does not list what waits for you")
        XCTAssertTrue(app.buttons["allow-c3"].exists, "No Allow beside the ask on Home")
        attach("home")

        openComputer("todo", named: "To-Do-List")
        let badge = app.buttons["asks-elsewhere"]
        XCTAssertTrue(badge.waitForExistence(timeout: 3), "No count of what waits on the other computers")
        badge.tap()
        XCTAssertTrue(home.waitForExistence(timeout: 5), "The count did not go Home")

        openComputer("mac", named: "ThinkPad")
        XCTAssertFalse(app.buttons["asks-elsewhere"].exists, "ThinkPad counts its own ask as elsewhere")
        goBack(from: "ThinkPad")
        XCTAssertTrue(home.waitForExistence(timeout: 5), "Back from ThinkPad did not go Home")

        app.buttons["allow-c3"].tap()
        XCTAssertTrue(waitGone(ask, timeout: 8), "Allow on Home did not answer the ask")
    }

    func testSettingsAreTopRightAndHistoryIsAtTheTopOfFiles() {
        openComputer("todo", named: "To-Do-List")
        app.buttons["computer-settings"].tap()
        XCTAssertTrue(app.navigationBars["Settings"].waitForExistence(timeout: 5), "The gear did not open Settings")
        XCTAssertFalse(app.descendants(matching: .any)["computer-history"].exists, "History is still in Settings")
        goBack(from: "Settings")

        XCTAssertTrue(app.buttons["tab-Files"].waitForExistence(timeout: 5))
        app.buttons["tab-Files"].tap()
        let history = app.buttons["computer-history"]
        XCTAssertTrue(history.waitForExistence(timeout: 5))
        history.tap()
        XCTAssertTrue(app.navigationBars["History"].waitForExistence(timeout: 5), "History did not open")
        XCTAssertTrue(app.buttons["tab-Files"].isSelected)
        app.buttons["tab-Chats"].tap()
        XCTAssertTrue(app.buttons["chat-c1"].waitForExistence(timeout: 5))
    }

    /// Home's New: one CTA on Home (no second "use your own" tile beside it). It opens the new-computer page,
    /// where "Use it instead" is a quiet link at the bottom; pressing Get makes the computer and opens its page.
    func testANewCloudComputerOpensItsPage() {
        XCTAssertTrue(home.waitForExistence(timeout: 15), "Home never appeared")
        XCTAssertFalse(app.buttons["home-own"].exists, "Home should not split New and Use Your Own into two CTAs")
        let get = openNewComputerPage()
        XCTAssertEqual(get.label, "Get a Cloud Computer")
        XCTAssertTrue(app.buttons["use-own-computer"].exists, "No quiet link for your own Mac or PC on New Computer")

        get.tap()
        attach("new computer, filling in", after: 0.7)
        XCTAssertTrue(app.buttons["tab-Chats"].waitForExistence(timeout: 10), "The new computer's page did not open")
        XCTAssertFalse(app.navigationBars["New Cloud Computer"].exists, "Still on New Cloud Computer")
        settle()
        goBack(from: nil)
        XCTAssertTrue(home.waitForExistence(timeout: 5), "Back from the new computer did not go Home")
    }

    /// When the cloud says no, the page says why under the button; Try Again tries the same computer.
    /// With no room left on the plan, the button rests.
    func testANewComputerTheCloudWontMakeSaysWhy() {
        // The former English trigger must not turn a generic failure into a limit.
        let unreachable = "Your plan has no room for another cloud computer."
        launch(failingCreateWith: unreachable)
        var get = openNewComputerPage()
        get.tap()
        XCTAssertTrue(app.staticTexts[unreachable].waitForExistence(timeout: 5), "The reason did not show")
        XCTAssertTrue(app.buttons["Try Again"].waitForExistence(timeout: 3), "No Try Again")
        attach("new computer, failed")

        let noRoom = "已达到云电脑数量上限。"
        launch(failingCreateWith: noRoom, projectLimit: true)
        get = openNewComputerPage()
        get.tap()
        XCTAssertTrue(app.staticTexts[noRoom].waitForExistence(timeout: 5), "The reason did not show")
        XCTAssertFalse(get.isEnabled, "With no room left the button should rest")
        attach("new computer, no room")
    }

    // MARK: - Helpers

    private var home: XCUIElement { app.navigationBars["Computers"] }

    /// Home's New tile; returns the new-computer page's button.
    private func openNewComputerPage() -> XCUIElement {
        XCTAssertTrue(home.waitForExistence(timeout: 15), "Home never appeared")
        let new = app.buttons["home-new"]
        XCTAssertTrue(new.waitForExistence(timeout: 5), "No New cloud computer on Home")
        new.tap()
        let get = app.buttons["new-cloud-computer"]
        XCTAssertTrue(get.waitForExistence(timeout: 5), "New did not open the new-computer page")
        return get
    }

    private func openComputer(_ id: String, named name: String) {
        XCTAssertTrue(home.waitForExistence(timeout: 15), "Home never appeared")
        let tile = app.buttons["computer-\(id)"]
        XCTAssertTrue(tile.waitForExistence(timeout: 5), "No tile for \(name) on Home")
        XCTAssertTrue(tile.wait(for: \.isHittable, toEqual: true, timeout: 5), "\(name) cannot be tapped")
        // A single short press spans a few frames even on a busy simulator.
        // Keep it well below the context menu threshold and verify the destination.
        tile.press(forDuration: 0.12)
        XCTAssertTrue(app.navigationBars[name].waitForExistence(timeout: 5), "\(name)'s page did not open")
        settle()
    }

    /// The bar's Back. (Whether one step back is Home is what these tests check; the edge swipe itself is
    /// `testBackAndASwipeFromTheLeftEdgeGoHome`.)
    private func goBack(from page: String?) {
        let bar = page.map { app.navigationBars[$0] } ?? app.navigationBars.firstMatch
        let back = bar.buttons.matching(NSPredicate(format: "label IN %@", ["Computers", "To-Do-List", "ThinkPad", "Back"])).firstMatch
        XCTAssertTrue(back.waitForExistence(timeout: 3), "No Back on the page")
        back.tap()
    }

    private func swipeFromLeftEdge() {
        // Give UIKit multiple frames to recognize the edge pan even on a busy
        // simulator. A single continuous gesture must still pop exactly once.
        drag(from: CGVector(dx: 0.015, dy: 0.5), to: CGVector(dx: 0.9, dy: 0.5), slow: true)
    }

    private func drag(from start: CGVector, to end: CGVector, slow: Bool = false) {
        let a = app.coordinate(withNormalizedOffset: start)
        let b = app.coordinate(withNormalizedOffset: end)
        a.press(forDuration: slow ? 0.05 : 0.01, thenDragTo: b, withVelocity: slow ? .slow : .fast, thenHoldForDuration: slow ? 0.3 : 0)
        settle()
    }

    private func waitGone(_ element: XCUIElement, timeout: TimeInterval) -> Bool {
        let end = Date().addingTimeInterval(timeout)
        while Date() < end {
            if !element.exists { return true }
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

    /// Lets a transition finish before looking.
    private func settle() {
        _ = app.wait(for: .runningForeground, timeout: 1)
        Thread.sleep(forTimeInterval: 1.0)
    }
}
