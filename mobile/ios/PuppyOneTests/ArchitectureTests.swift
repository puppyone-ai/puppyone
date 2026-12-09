import os
import XCTest
@testable import PuppyOne

@MainActor
final class ArchitectureTests: XCTestCase {
    // MARK: - Backend Services (B1)

    func testSampleBackendExposesLocalServicesOnly() {
        let backend = SampleBackend(capabilities: .all)
        XCTAssertEqual(backend.capabilities, .all)
        XCTAssertNil(backend.files)
        XCTAssertNil(backend.screen)
        XCTAssertNil(backend.agents)
        XCTAssertNotNil(backend.admin)
        XCTAssertNotNil(backend.localContent)
        XCTAssertFalse(backend.chats.syncsRemoteHistory)

        let store = AppStore(backend: backend, preferences: Preferences.ephemeral())
        XCTAssertEqual(store.loadState, .ready)
        XCTAssertFalse(store.directory.computers.isEmpty)
        XCTAssertEqual(store.directory.folded, ["p44", "issues"])
    }

    #if DEBUG
    func testCoreByoDemoBackendExposesRemoteServicesAndOmitsSampleServices() {
        let backend = CoreBackend.byoDemo(mode: "menu")
        XCTAssertEqual(backend.capabilities, .real)
        XCTAssertNotNil(backend.files)
        XCTAssertNotNil(backend.screen)
        XCTAssertNotNil(backend.agents)
        XCTAssertNil(backend.admin)
        XCTAssertNil(backend.localContent)
        XCTAssertTrue(backend.chats.syncsRemoteHistory)
    }
    #endif

    // MARK: - Approvals (B6)

    func testDecideDoesNothingWithoutApprovalId() {
        let store = AppStore.sample()
        guard let chat = store.directory.chat("c3") else {
            return XCTFail("Expected sample approval chat c3")
        }
        XCTAssertEqual(chat.st, .approval)
        XCTAssertNotNil(chat.approvalId)

        chat.approvalId = nil
        let turnsBefore = chat.turns
        store.decide("c3", .once)

        XCTAssertEqual(chat.st, .approval)
        XCTAssertEqual(chat.turns, turnsBefore)
    }

    func testSampleApprovalAllowsAndDeniesWithRealApprovalId() async {
        let storeAllow = AppStore.sample()
        XCTAssertNotNil(storeAllow.directory.chat("c3")?.approvalId)
        storeAllow.decide("c3", .once)
        await storeAllow.refreshChatAsync("c3")
        XCTAssertEqual(storeAllow.directory.chat("c3")?.st, .working)
        XCTAssertNil(storeAllow.directory.chat("c3")?.turns.last?.ask)

        let storeDeny = AppStore.sample()
        XCTAssertNotNil(storeDeny.directory.chat("c3")?.approvalId)
        storeDeny.decide("c3", .deny)
        await storeDeny.refreshChatAsync("c3")
        XCTAssertEqual(storeDeny.directory.chat("c3")?.st, .done)
        XCTAssertNil(storeDeny.directory.chat("c3")?.turns.last?.ask)
    }

    // MARK: - In-Place Session Merge (B4)

    func testChatModelMergeSessionsPreservesOpenTurnsAndDeduplicatesClaimedLocalChats() {
        let openChat = ChatModel(
            id: "s1",
            c: "c1",
            a: "puppy",
            t: "",
            tm: "",
            st: .working,
            turns: [Turn(u: "Still running", startedAt: nil)]
        )
        let localChat = ChatModel(
            id: "new-1",
            c: "c1",
            a: "claude",
            t: "Local",
            tm: "Now",
            st: .done,
            turns: [Turn(u: "Local prompt", startedAt: nil)],
            sessionId: "s2"
        )
        let rows = [
            SessionInfo(id: "s1", computerId: "c1", title: "Fetched Title", agentId: "cloud_pi", ownerName: nil, updatedAt: "2026-12-10T01:00:00Z", shared: false),
            SessionInfo(id: "s2", computerId: "c1", title: "Server S2", agentId: "claude", ownerName: nil, updatedAt: "2026-12-10T01:05:00Z", shared: false),
            SessionInfo(id: "s3", computerId: "c1", title: "Other Chat", agentId: "codex", ownerName: nil, updatedAt: "2026-12-10T00:50:00Z", shared: false),
        ]

        let merged = ChatModel.mergeSessions(
            computerId: "c1",
            rows: rows,
            existing: [openChat, localChat],
            byId: ["s1": openChat, "new-1": localChat],
            openIds: ["s1"],
            computerName: "Box"
        )

        XCTAssertEqual(merged.map { $0.id }, ["new-1", "s1", "s3"])
        XCTAssertEqual(merged[1].turns.count, 1)
        XCTAssertEqual(merged[1].t, "Fetched Title")
    }

    func testMergeSessionsReusesExistingChatModelIdentityAndPreservesExpandedSteps() {
        let rows1 = [
            SessionInfo(id: "s1", computerId: "c1", title: "Initial Title", agentId: "cloud_pi", ownerName: nil, updatedAt: "2026-12-10T01:00:00Z", shared: false),
            SessionInfo(id: "s2", computerId: "c1", title: "Second Chat", agentId: "claude", ownerName: "Alex", updatedAt: "2026-12-10T01:05:00Z", shared: true),
        ]

        let first = ChatModel.mergeSessions(
            computerId: "c1",
            rows: rows1,
            existing: [],
            byId: [:],
            openIds: [],
            computerName: "Box"
        )
        XCTAssertEqual(first.map(\.id), ["s2", "s1"])
        first[1].toggleStep("0:0")
        first[1].toggleStep("0:2")

        let rows2 = [
            SessionInfo(id: "s1", computerId: "c1", title: "Updated Title", agentId: "cloud_pi", ownerName: nil, updatedAt: "2026-12-10T01:00:00Z", shared: false),
            SessionInfo(id: "s2", computerId: "c1", title: "Second Chat", agentId: "claude", ownerName: "Alex", updatedAt: "2026-12-10T01:05:00Z", shared: true),
        ]
        let byId = Dictionary(uniqueKeysWithValues: first.map { ($0.id, $0) })
        let second = ChatModel.mergeSessions(
            computerId: "c1",
            rows: rows2,
            existing: first,
            byId: byId,
            openIds: [],
            computerName: "Box"
        )

        XCTAssertEqual(second.count, 2)
        XCTAssertTrue(second[0] === first[0])
        XCTAssertTrue(second[1] === first[1])
        XCTAssertEqual(second[1].expandedSteps, ["0:0", "0:2"])
        XCTAssertEqual(second[1].t, "Updated Title")
    }

    func testRefreshingUnchangedSessionsDoesNotInvalidateStoreObservation() {
        let store = AppStore.sample()
        let rows = [
            SessionInfo(id: "sess-a", computerId: "todo", title: "Stable Chat", agentId: "claude", ownerName: nil, updatedAt: "2026-12-10T01:00:00Z", shared: false),
            SessionInfo(id: "sess-b", computerId: "todo", title: "Older Chat", agentId: "cloud_pi", ownerName: nil, updatedAt: "2026-12-10T00:30:00Z", shared: false),
        ]
        store.backendDidUpdateSessions(computerId: "todo", sessions: rows)
        guard let chatA = store.directory.chat("sess-a") else {
            return XCTFail("Expected sess-a")
        }

        let invalidated = OSAllocatedUnfairLock(initialState: false)
        withObservationTracking {
            _ = store.directory.computers
            _ = store.directory.presence
            _ = store.directory.chatOrder
            _ = store.directory.chatsById
            _ = chatA.t
            _ = chatA.tm
            _ = chatA.previewText
        } onChange: {
            invalidated.withLock { $0 = true }
        }

        store.backendDidUpdateSessions(computerId: "todo", sessions: rows)
        XCTAssertFalse(invalidated.withLock { $0 })
        XCTAssertTrue(store.directory.chat("sess-a") === chatA)
    }

    // MARK: - Out-of-Order Async Snapshots (B2)

    func testOutOfOrderSnapshotsDiscardStaleResult() async {
        final class ControlledChatHandle: ChatHandle {
            private var continuations: [CheckedContinuation<ChatSnapshot, Never>] = []
            private var waiters: [CheckedContinuation<Void, Never>] = []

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
            func leave() {}
        }

        let store = AppStore.sample()
        let handle = ControlledChatHandle()
        // Use idle chat "c1" so SampleBackend.startSampleWork() never races with this test.
        store.open["c1"] = handle

        let staleTask = Task { await store.refreshChatAsync("c1") }
        await handle.waitUntilPending(1)

        let newerTask = Task { await store.refreshChatAsync("c1") }
        await handle.waitUntilPending(2)

        let newerSnap = ChatSnapshot(
            turns: [Turn(u: "Prompt", steps: [], a: [Block(t: "p", text: "Newer answer")], tl: [], startedAt: nil)],
            state: .done,
            sessionId: nil,
            title: "Newer Title",
            timeLabel: "Now",
            approvalId: nil,
            canAllowAlways: true,
            teammate: false,
            error: nil
        )
        let staleSnap = ChatSnapshot(
            turns: [Turn(u: "Prompt", steps: [], a: [Block(t: "p", text: "Stale answer")], tl: [], startedAt: nil)],
            state: .working,
            sessionId: nil,
            title: "Stale Title",
            timeLabel: "Old",
            approvalId: nil,
            canAllowAlways: true,
            teammate: false,
            error: nil
        )

        // Newer snapshot completes BEFORE stale snapshot.
        handle.resolve(at: 1, snapshot: newerSnap)
        await newerTask.value
        XCTAssertEqual(store.directory.chat("c1")?.t, "Newer Title")
        XCTAssertEqual(store.directory.chat("c1")?.turns.last?.a.last?.text, "Newer answer")

        // Stale snapshot completes AFTER newer snapshot and MUST be discarded.
        handle.resolve(at: 0, snapshot: staleSnap)
        await staleTask.value
        XCTAssertEqual(store.directory.chat("c1")?.t, "Newer Title")
        XCTAssertEqual(store.directory.chat("c1")?.st, .done)
        XCTAssertEqual(store.directory.chat("c1")?.turns.last?.a.last?.text, "Newer answer")
    }

    // MARK: - StressChatHandle & Signpost Stats (B3)

    #if DEBUG
    func testStressChatHandleSynthesizesLongChatAndReusesUnchangedTurns() async {
        let handle = StressChatHandle(title: "Long Chat", completedTurnCount: 51)
        let snap1 = await handle.snapshot()
        XCTAssertEqual(snap1.turns.count, 52)
        XCTAssertFalse(snap1.turns[0].mdBlocks.isEmpty)

        await handle.appendCharacter("A")
        let snap2 = await handle.snapshot()
        XCTAssertEqual(snap2.turns.count, 52)
        XCTAssertEqual(snap1.turns[0], snap2.turns[0])
        XCTAssertEqual(snap1.turns[50], snap2.turns[50])
        XCTAssertNotEqual(snap1.turns[51], snap2.turns[51])
    }

    func testLatencySummaryComputesP50AndP95() {
        let samples = (1...100).map(Double.init)
        let summary = LatencySummary.compute(samplesMs: samples)
        XCTAssertEqual(summary.count, 100)
        XCTAssertEqual(summary.p50Ms, 50.0, accuracy: 0.001)
        XCTAssertEqual(summary.p95Ms, 95.0, accuracy: 0.001)
        XCTAssertEqual(summary.maxMs, 100.0, accuracy: 0.001)
    }
    #endif

    // MARK: - Split Store & Persisted Preferences (B5)

    func testPreferencesPersistsAllFieldsAcrossInstances() {
        let suiteName = "ai.puppyone.mobile.tests.prefs.\(UUID().uuidString)"
        guard let defaults = UserDefaults(suiteName: suiteName) else {
            return XCTFail("Unable to create isolated UserDefaults suite")
        }
        defer { defaults.removePersistentDomain(forName: suiteName) }

        let first = Preferences(defaults: defaults)
        XCTAssertEqual(first.appearance, .system)
        XCTAssertTrue(first.notifyFinish)
        XCTAssertTrue(first.notifyNeedsMe)
        XCTAssertFalse(first.notifySleepWake)
        XCTAssertTrue(first.askBeforeCommands)

        first.appearance = .dark
        first.notifyFinish = false
        first.notifyNeedsMe = false
        first.notifySleepWake = true
        first.askBeforeCommands = false

        let reloaded = Preferences(defaults: defaults)
        XCTAssertEqual(reloaded.appearance, .dark)
        XCTAssertFalse(reloaded.notifyFinish)
        XCTAssertFalse(reloaded.notifyNeedsMe)
        XCTAssertTrue(reloaded.notifySleepWake)
        XCTAssertFalse(reloaded.askBeforeCommands)
    }

    func testNavigatorTracksRoutesSheetsAndReset() {
        let nav = Navigator()
        nav.openComputerDetails("todo", tab: .screen)
        nav.startNewChat("todo", folder: "docs", text: "Hello")
        nav.toggleTakeOver("todo")
        nav.islandExpanded = true

        XCTAssertEqual(nav.computerTab["todo"], .screen)
        XCTAssertEqual(nav.path, [.computerDetails("todo")])
        XCTAssertTrue(nav.showNewChat)
        XCTAssertEqual(nav.newChatPlace, Place(cid: "todo", folder: "docs"))
        XCTAssertEqual(nav.newChatText, "Hello")
        XCTAssertTrue(nav.tookOver.contains("todo"))

        nav.reset()
        XCTAssertTrue(nav.path.isEmpty)
        XCTAssertFalse(nav.showNewChat)
        XCTAssertNil(nav.newChatPlace)
        XCTAssertEqual(nav.newChatText, "")
        XCTAssertFalse(nav.islandExpanded)
        XCTAssertTrue(nav.tookOver.isEmpty)
    }
}
