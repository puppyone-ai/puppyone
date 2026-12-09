import os
import XCTest
@testable import PuppyOne

@MainActor
final class CoreSyncTests: XCTestCase {
    // MARK: - Coalescer

    func testCoalescerMergesMultipleTriggersWithinWindowIntoOne() async {
        var fired: [String] = []
        let coalescer = Coalescer<String>(window: .milliseconds(50)) { key in
            fired.append(key)
        }

        for _ in 0..<10 {
            coalescer.schedule("chat-1")
            try? await Task.sleep(for: .milliseconds(3))
        }
        try? await Task.sleep(for: .milliseconds(100))

        XCTAssertEqual(fired, ["chat-1"])
    }

    func testCoalescerKeepsDifferentKeysIndependent() async {
        var fired: [String] = []
        let coalescer = Coalescer<String>(window: .milliseconds(40)) { key in
            fired.append(key)
        }

        coalescer.schedule("chat-a")
        coalescer.schedule("chat-b")
        coalescer.schedule("chat-a")
        coalescer.schedule("chat-b")
        try? await Task.sleep(for: .milliseconds(100))

        XCTAssertEqual(Set(fired), ["chat-a", "chat-b"])
        XCTAssertEqual(fired.count, 2)
    }

    func testCoalescerCancelPreventsScheduledExecution() async {
        var fired: [String] = []
        let coalescer = Coalescer<String>(window: .milliseconds(50)) { key in
            fired.append(key)
        }

        coalescer.schedule("chat-1")
        coalescer.cancel("chat-1")
        try? await Task.sleep(for: .milliseconds(100))

        XCTAssertTrue(fired.isEmpty)
    }

    // MARK: - TurnCache

    private func makeTurnInfo(id: String, prompt: String, answer: String, running: Bool = false) -> TurnInfo {
        TurnInfo(
            id: id,
            prompt: prompt,
            sender: nil,
            steps: [],
            answer: answer,
            answerBlocks: [],
            running: running,
            status: running ? "running" : "completed",
            startedAtMs: 1_700_000_000_000,
            durationMs: running ? nil : 1_200
        )
    }

    func testTurnCacheReusesUnchangedTurnWithoutReconverting() {
        var cache = TurnCache()
        var convertedIds: [String] = []
        let t0 = makeTurnInfo(id: "t0", prompt: "First", answer: "Done")

        let first = cache.merge(turns: [t0], pendingPrompt: nil, approval: nil, convert: { info in
            convertedIds.append(info.id)
            return Turn(core: info)
        })
        let second = cache.merge(turns: [t0], pendingPrompt: nil, approval: nil, convert: { info in
            convertedIds.append(info.id)
            return Turn(core: info)
        })

        XCTAssertEqual(convertedIds, ["t0"])
        XCTAssertEqual(first, second)
    }

    func testTurnCacheReconvertsOnlyChangedTurn() {
        var cache = TurnCache()
        var convertedIds: [String] = []
        let t0 = makeTurnInfo(id: "t0", prompt: "First", answer: "Done")
        let t1a = makeTurnInfo(id: "t1", prompt: "Second", answer: "Hel", running: true)
        let t1b = makeTurnInfo(id: "t1", prompt: "Second", answer: "Hello", running: true)

        let first = cache.merge(turns: [t0, t1a], pendingPrompt: nil, approval: nil, convert: { info in
            convertedIds.append(info.id)
            return Turn(core: info)
        })
        convertedIds.removeAll()

        let second = cache.merge(turns: [t0, t1b], pendingPrompt: nil, approval: nil, convert: { info in
            convertedIds.append(info.id)
            return Turn(core: info)
        })

        XCTAssertEqual(convertedIds, ["t1"])
        XCTAssertEqual(first[0], second[0])
        XCTAssertEqual(second.count, 2)
    }

    func testTurnCacheKeepsPendingPromptIdStableAcrossRefreshes() {
        var cache = TurnCache()
        let fixedNow = Date(timeIntervalSince1970: 1_700_000_000)

        let first = cache.merge(turns: [], pendingPrompt: "Run tests", approval: nil, now: { fixedNow })
        let second = cache.merge(
            turns: [],
            pendingPrompt: "Run tests",
            approval: nil,
            now: { fixedNow.addingTimeInterval(5) }
        )

        XCTAssertEqual(first.count, 1)
        XCTAssertEqual(second.count, 1)
        XCTAssertEqual(first[0].id, second[0].id)
        XCTAssertEqual(first[0].startedAt, fixedNow)
        XCTAssertEqual(second[0].startedAt, fixedNow)
    }

    func testTurnCacheAttachesAndClearsApprovalWithoutStaleState() {
        var cache = TurnCache()
        let t0 = makeTurnInfo(id: "t0", prompt: "Push branch", answer: "", running: true)
        let approval = ApprovalInfo(
            requestId: "req-1",
            title: "Run command",
            command: "git push",
            cwd: nil,
            reason: "Publish branch",
            canAllowAlways: true,
            resolving: false
        )

        let withApproval = cache.merge(turns: [t0], pendingPrompt: nil, approval: approval)
        XCTAssertEqual(withApproval.last?.ask?.cmd, "git push")

        let cleared = cache.merge(turns: [t0], pendingPrompt: nil, approval: nil)
        XCTAssertNil(cleared.last?.ask)
    }

    // MARK: - Presence Cache

    func testPresenceCacheReflectsWorkingApprovalAndSleepTransitions() {
        let store = AppStore.sample()
        XCTAssertEqual(store.presence["todo"]?.tone, .live)
        XCTAssertEqual(store.presence["mac"]?.tone, .need)
        XCTAssertEqual(store.presence["bondi"]?.tone, .asleep)

        store.backend.sleep(computerId: "todo")
        // Working chat takes precedence over asleep unless computer is waking/restarting/creating,
        // while stopping the working chat exposes asleep.
        store.stop("c2")
        XCTAssertEqual(store.presence["todo"]?.tone, .asleep)
        XCTAssertFalse(store.isBusy("todo"))
    }

    // MARK: - ChatModel & TurnView

    func testChatModelExpandedStepsPersistAndScopePerTurn() {
        let model = ChatModel(id: "c1", c: "todo", a: "claude", t: "Chat", tm: "1m", st: .done)
        model.toggleStep("0:1")
        model.toggleStep("1:0")

        XCTAssertEqual(model.expandedKeys(forTurn: 0), ["0:1"])
        XCTAssertEqual(model.expandedKeys(forTurn: 1), ["1:0"])

        model.toggleStep("0:1")
        XCTAssertTrue(model.expandedKeys(forTurn: 0).isEmpty)
        XCTAssertEqual(model.expandedKeys(forTurn: 1), ["1:0"])
    }

    func testTurnViewEqualityIgnoresClosuresAndDetectsValueChanges() {
        let t1 = Turn(u: "Hello", steps: [], a: [Block(t: "p", text: "Hi")], tl: [], startedAt: nil)
        var t2 = t1
        t2.a[0].text = "Hi there"

        let v1 = TurnView(
            turn: t1,
            index: 0,
            live: false,
            agent: .claude,
            isCloud: true,
            computerId: "todo",
            computerName: "My Todo",
            expandedSteps: ["0:0"],
            onToggleStep: { _ in },
            onOpenDiff: { _, _, _ in },
            showTimeline: {}
        )
        let v1Same = TurnView(
            turn: t1,
            index: 0,
            live: false,
            agent: .claude,
            isCloud: true,
            computerId: "todo",
            computerName: "My Todo",
            expandedSteps: ["0:0"],
            onToggleStep: { _ in },
            onOpenDiff: { _, _, _ in },
            showTimeline: {}
        )
        let v2ChangedTurn = TurnView(
            turn: t2,
            index: 0,
            live: false,
            agent: .claude,
            isCloud: true,
            computerId: "todo",
            computerName: "My Todo",
            expandedSteps: ["0:0"],
            onToggleStep: { _ in },
            onOpenDiff: { _, _, _ in },
            showTimeline: {}
        )
        let v2ChangedExpanded = TurnView(
            turn: t1,
            index: 0,
            live: false,
            agent: .claude,
            isCloud: true,
            computerId: "todo",
            computerName: "My Todo",
            expandedSteps: [],
            onToggleStep: { _ in },
            onOpenDiff: { _, _, _ in },
            showTimeline: {}
        )

        XCTAssertEqual(v1, v1Same)
        XCTAssertNotEqual(v1, v2ChangedTurn)
        XCTAssertNotEqual(v1, v2ChangedExpanded)
    }

    // MARK: - Backend & Session Merge

    func testSampleBackendUsesLocalPresentationsAndAllCapabilitiesByDefault() {
        let backend = SampleBackend(capabilities: .all)
        XCTAssertEqual(backend.capabilities, .all)
        XCTAssertEqual(backend.filesPresentation, .local)
        XCTAssertEqual(backend.screenPresentation, .simulated)
        XCTAssertEqual(backend.agentCatalogMode, .staticList)
        XCTAssertFalse(backend.syncsRemoteHistory)

        let store = AppStore(backend: backend)
        XCTAssertEqual(store.loadState, .ready)
        XCTAssertFalse(store.computers.isEmpty)
    }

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

    // MARK: - Approvals (B6)

    func testDecideDoesNothingWithoutApprovalId() {
        let store = AppStore.sample()
        guard let chat = store.chat("c3") else {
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

    func testSampleApprovalAllowsAndDeniesWithRealApprovalId() {
        let storeAllow = AppStore.sample()
        XCTAssertNotNil(storeAllow.chat("c3")?.approvalId)
        storeAllow.decide("c3", .once)
        XCTAssertEqual(storeAllow.chat("c3")?.st, .working)
        XCTAssertNil(storeAllow.chat("c3")?.turns.last?.ask)

        let storeDeny = AppStore.sample()
        XCTAssertNotNil(storeDeny.chat("c3")?.approvalId)
        storeDeny.decide("c3", .deny)
        XCTAssertEqual(storeDeny.chat("c3")?.st, .done)
        XCTAssertNil(storeDeny.chat("c3")?.turns.last?.ask)
    }

    // MARK: - In-Place Session Merge (B4)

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
        guard let chatA = store.chat("sess-a") else {
            return XCTFail("Expected sess-a")
        }

        let invalidated = OSAllocatedUnfairLock(initialState: false)
        withObservationTracking {
            _ = store.computers
            _ = store.presence
            _ = store.chatOrder
            _ = store.chatsById
            _ = chatA.t
            _ = chatA.tm
            _ = chatA.previewText
        } onChange: {
            invalidated.withLock { $0 = true }
        }

        store.backendDidUpdateSessions(computerId: "todo", sessions: rows)
        XCTAssertFalse(invalidated.withLock { $0 })
        XCTAssertTrue(store.chat("sess-a") === chatA)
    }
}
