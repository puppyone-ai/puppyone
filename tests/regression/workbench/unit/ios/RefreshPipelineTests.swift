import XCTest
@testable import PuppyOne

/// The chat refresh pipeline: change event → `Coalescer` → single-flight read → `SnapshotGate` → apply.
@MainActor
final class RefreshPipelineTests: XCTestCase {
    // MARK: - Test handles

    /// Reads take a fixed time and return the newest value seen when the read ends, like `live.info()`.
    final class SlowChatHandle: ChatHandle {
        var value = 0
        private(set) var reads = 0
        private(set) var maxInFlight = 0
        private var inFlight = 0
        let readTime: Duration

        init(readTime: Duration) {
            self.readTime = readTime
        }

        func snapshot() async -> ChatSnapshot {
            reads += 1
            inFlight += 1
            maxInFlight = max(maxInFlight, inFlight)
            try? await Task.sleep(for: readTime)
            inFlight -= 1
            return .titled("v\(value)")
        }

        func send(text: String, attachments: [String]) throws {}
        func stop() {}
        func approve(requestId: String, decision: Decision) {}
        func leave() {}
    }

    /// Reads wait until the test resolves them.
    final class ControlledChatHandle: ChatHandle {
        private var continuations: [CheckedContinuation<ChatSnapshot, Never>] = []
        private var waiters: [CheckedContinuation<Void, Never>] = []
        private(set) var left = false

        func snapshot() async -> ChatSnapshot {
            await withCheckedContinuation { cont in
                continuations.append(cont)
                if !waiters.isEmpty {
                    waiters.removeFirst().resume()
                }
            }
        }

        func waitUntilPending(_ target: Int) async {
            while continuations.count < target {
                await withCheckedContinuation { cont in
                    waiters.append(cont)
                }
            }
        }

        func resolve(at index: Int, snapshot: ChatSnapshot) {
            continuations[index].resume(returning: snapshot)
        }

        func send(text: String, attachments: [String]) throws {}
        func stop() {}
        func approve(requestId: String, decision: Decision) {}
        func leave() {
            left = true
        }
    }

    // MARK: - Single-flight reads (C1)

    func testReadsNeverOverlapAndEndOnTheLatestState() async throws {
        let store = AppStore.sample()
        let handle = SlowChatHandle(readTime: .milliseconds(200))
        // "c1" is idle in the sample data, so the sample simulator never touches it.
        store.workspace("todo").chats.open["c1"] = handle

        let clock = ContinuousClock()
        let started = clock.now
        for _ in 0..<60 {
            handle.value += 1
            store.backendDidChangeChat("c1", immediate: false)
            try await Task.sleep(for: .milliseconds(33))
        }
        let streamed = started.duration(to: clock.now)
        // Let the coalescer fire and the follow-up read finish.
        try await Task.sleep(for: .milliseconds(800))

        let streamedMs = Double(streamed.components.seconds) * 1000
            + Double(streamed.components.attoseconds) / 1e15
        XCTAssertEqual(handle.maxInFlight, 1, "two reads of one chat ran at the same time")
        XCTAssertLessThanOrEqual(handle.reads, Int(streamedMs / 200) + 2)
        XCTAssertGreaterThanOrEqual(handle.reads, 3, "reads must keep up while events stream")
        XCTAssertEqual(store.directory.chat("c1")?.t, "v60")
    }

    func testACallDuringAReadWaitsForTheFollowUpRead() async {
        let store = AppStore.sample()
        let handle = ControlledChatHandle()
        store.workspace("todo").chats.open["c1"] = handle

        let first = Task { await store.chats(for: "c1")?.refreshChatAsync("c1") }
        await handle.waitUntilPending(1)
        var secondDone = false
        let second = Task {
            await store.chats(for: "c1")?.refreshChatAsync("c1")
            secondDone = true
        }
        await Task.yield()

        handle.resolve(at: 0, snapshot: .titled("Read 1"))
        await handle.waitUntilPending(2)
        XCTAssertEqual(store.directory.chat("c1")?.t, "Read 1")
        XCTAssertFalse(secondDone, "the second call must wait for a read that started after it")

        handle.resolve(at: 1, snapshot: .titled("Read 2"))
        await first.value
        await second.value
        XCTAssertTrue(secondDone)
        XCTAssertEqual(store.directory.chat("c1")?.t, "Read 2")
    }

    func testSingleFlightCollapsesTriggersIntoOneFollowUp() {
        var flight = SingleFlight<String>()
        XCTAssertTrue(flight.start("a"))
        XCTAssertFalse(flight.start("a"))
        XCTAssertFalse(flight.start("a"))
        XCTAssertTrue(flight.start("b"))
        XCTAssertTrue(flight.finish("a"), "one follow-up read for the triggers that came in")
        XCTAssertFalse(flight.finish("a"))
        XCTAssertFalse(flight.isRunning("a"))
        XCTAssertFalse(flight.start("b"))
        flight.dropPending("b")
        XCTAssertFalse(flight.finish("b"))
        XCTAssertFalse(flight.isRunning("b"))
    }

    // MARK: - Gate (close / sign-out)

    func testClosingAChatDiscardsTheReadStillInFlight() async {
        let store = AppStore.sample()
        let handle = ControlledChatHandle()
        store.workspace("todo").chats.open["c1"] = handle
        let before = store.directory.chat("c1")?.t

        let task = Task { await store.chats(for: "c1")?.refreshChatAsync("c1") }
        await handle.waitUntilPending(1)
        store.workspace("todo").chats.closeChat("c1")
        XCTAssertNil(store.workspace("todo").chats.open["c1"])
        XCTAssertTrue(handle.left)

        handle.resolve(at: 0, snapshot: .titled("Late"))
        await task.value
        XCTAssertEqual(store.directory.chat("c1")?.t, before)
    }

    func testSwitchingTabsKeepsOneRemoteReaderUntilLeavingTheComputer() throws {
        let store = AppStore.sample()
        let nav = store.navigator
        let handle = ControlledChatHandle()
        store.workspace("todo").chats.open["c1"] = handle
        nav.openComputer("todo")
        nav.path.append(.chat("c1"))
        nav.selectTab(.files, on: "todo")
        XCTAssertFalse(handle.left)
        nav.path.append(.file("todo", ["workspace", "README.md"]))
        nav.selectTab(.chats, on: "todo")
        XCTAssertTrue(store.workspace("todo").chats.open["c1"] as? ControlledChatHandle === handle)
        nav.selectTab(.screen, on: "todo")
        nav.path.removeAll()
        XCTAssertTrue(handle.left)
        XCTAssertNil(store.workspace("todo").chats.open["c1"])
    }

    func testDiscardingAParkedReplyReleasesTheReader() {
        for action in ["draft", "differentChat", "removed"] {
            let store = AppStore.sample()
            let nav = store.navigator
            let handle = ControlledChatHandle()
            store.workspace("todo").chats.open["c1"] = handle
            nav.openComputer("todo")
            nav.path.append(.chat("c1"))
            nav.selectTab(.files, on: "todo")
            XCTAssertFalse(handle.left)
            switch action {
            case "draft": nav.selectTab(.chats, on: "todo", atRoot: true)
            case "differentChat": nav.path.append(.chat("c2"))
            default: nav.removeChatRoutes("c1")
            }
            XCTAssertTrue(handle.left)
            XCTAssertNil(store.workspace("todo").chats.open["c1"])
        }
    }

    func testClosingKeepsWorkingAndApprovalChatsOpen() throws {
        let store = AppStore.sample()
        let handle = ControlledChatHandle()
        store.workspace("todo").chats.open["c1"] = handle
        let chat = try XCTUnwrap(store.directory.chat("c1"))

        chat.st = .working
        store.workspace("todo").chats.closeChat("c1")
        XCTAssertNotNil(store.workspace("todo").chats.open["c1"])
        XCTAssertFalse(handle.left)

        chat.st = .approval
        store.workspace("todo").chats.closeChat("c1")
        XCTAssertNotNil(store.workspace("todo").chats.open["c1"])
        XCTAssertFalse(handle.left)

        chat.st = .done
        store.workspace("todo").chats.closeChat("c1")
        XCTAssertNil(store.workspace("todo").chats.open["c1"])
        XCTAssertTrue(handle.left)
    }

    func testSignOutDropsTheReadInFlightAndClearsState() async {
        let store = AppStore.sample()
        XCTAssertTrue(store.signedIn)
        let handle = ControlledChatHandle()
        store.workspace("todo").chats.open["c1"] = handle
        store.navigator.path = [.computer("todo")]

        let task = Task { await store.chats(for: "c1")?.refreshChatAsync("c1") }
        await handle.waitUntilPending(1)
        store.backendDidUpdateAccount(AccountInfo(state: .signedOut, email: nil, error: nil), signedIn: false)

        XCTAssertFalse(store.signedIn)
        XCTAssertTrue(handle.left)
        XCTAssertTrue(store.workspaces.isEmpty)
        XCTAssertTrue(store.navigator.path.isEmpty)
        XCTAssertTrue(store.directory.computers.isEmpty)
        XCTAssertTrue(store.directory.chatOrder.isEmpty)
        XCTAssertTrue(store.directory.presence.isEmpty)

        handle.resolve(at: 0, snapshot: .titled("Late"))
        await task.value
        XCTAssertNil(store.directory.chat("c1"))
        XCTAssertTrue(store.directory.chatsById.isEmpty)
    }
}

extension ChatSnapshot {
    static func titled(_ title: String) -> ChatSnapshot {
        ChatSnapshot(
            turns: [],
            state: .done,
            sessionId: nil,
            title: title,
            timeLabel: nil,
            approvalId: nil,
            canAllowAlways: true,
            teammate: false,
            error: nil
        )
    }
}
