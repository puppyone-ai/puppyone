import os
import XCTest
@testable import PuppyOne

@MainActor
final class ArchitectureTests: XCTestCase {
    func testFileTilesUseTheDirectoryRegistryForNamesAndPaths() {
        var node = FileNode(n: "Report.Final.MD", d: "Today")
        XCTAssertEqual(FileItem(sample: node).kind, "markdown")
        XCTAssertEqual(FileItem(sample: node).kind, fileDisplayKind(name: "docs/Report.Final.MD"))
        node.kids = []
        XCTAssertEqual(FileItem(sample: node).kind, "folder-empty")
    }

    // MARK: - Backend Services (B1)

    func testSampleBackendExposesLocalServicesOnly() {
        let backend = SampleBackend(onlyRealServices: false)
        XCTAssertNil(backend.files)
        XCTAssertNil(backend.screen)
        XCTAssertNil(backend.agents)
        XCTAssertNotNil(backend.admin)
        XCTAssertNotNil(backend.provisioning)
        XCTAssertNotNil(backend.chatEditing)
        XCTAssertNotNil(backend.terminal)
        XCTAssertNotNil(backend.localContent)
        XCTAssertFalse(backend.chats.syncsRemoteHistory)

        let store = AppStore(backend: backend, preferences: Preferences.ephemeral())
        XCTAssertEqual(store.loadState, .ready)
        XCTAssertFalse(store.directory.computers.isEmpty)
        XCTAssertEqual(store.directory.folded, ["p44", "issues"])
    }

    func testSampleRetryOnlyReplacesTheObservedRefusalOnce() throws {
        let backend = SampleBackend(onlyRealServices: false)
        let handle = try XCTUnwrap(backend.existingChatHandle("c1") as? SampleChatHandle)
        var failed = Turn(u: "Review the attachment")
        failed.attachments = ["workspace/README.md"]
        failed.retryId = failed.id
        failed.delivery = .unknown
        handle.state = .done
        handle.turns = [failed]
        handle.error = "No Host"
        try handle.retryRefused(requestId: failed.id)
        XCTAssertEqual(handle.turns, [failed])
        failed.delivery = .refused
        handle.turns = [failed]
        try handle.retryRefused(requestId: "stale")
        XCTAssertEqual(handle.turns, [failed])

        try handle.retryRefused(requestId: failed.id)
        let replacement = try XCTUnwrap(handle.turns.last)
        XCTAssertNotEqual(replacement.id, failed.id)
        XCTAssertEqual(replacement.u, failed.u)
        XCTAssertEqual(replacement.attachments, failed.attachments)
        XCTAssertNil(replacement.retryId)
        XCTAssertNil(handle.error)
        try handle.retryRefused(requestId: failed.id)
        XCTAssertEqual(handle.turns, [replacement])
    }

    #if DEBUG
    func testCloudAgentRowsAndActionsAreScopedToTheDisplayedAdmission() throws {
        let store = AppStore.byoDemo(mode: "menu")
        let machine = try XCTUnwrap(store.directory.computers.first)
        let row = try XCTUnwrap(store.agentsInfo(for: machine.id))
        XCTAssertEqual(row.target, machine.target)
        XCTAssertEqual(row.selectedCli, "codex")
        let stale = MachineTarget(id: machine.id, kind: .cloud, admission: "previous")
        XCTAssertFalse(store.selectCloudAgent(stale, cliId: nil, model: nil, effort: nil))
        var delayed = row
        delayed.target = stale
        delayed.selectedCli = nil
        store.backendDidUpdateAgents(delayed)
        XCTAssertEqual(store.agentsInfo(for: machine.id)?.selectedCli, "codex")
        XCTAssertTrue(store.selectCloudAgent(row.target, cliId: nil, model: nil, effort: nil))
        XCTAssertNil(store.agentsInfo(for: machine.id)?.selectedCli)
    }

    func testCoreByoDemoBackendExposesRemoteServicesAndOmitsSampleServices() {
        let backend = CoreBackend.byoDemo(mode: "menu")
        XCTAssertNotNil(backend.files)
        XCTAssertNotNil(backend.screen)
        XCTAssertNotNil(backend.agents)
        XCTAssertNil(backend.admin)
        XCTAssertNil(backend.provisioning)
        XCTAssertNil(backend.chatEditing)
        XCTAssertNil(backend.terminal)
        XCTAssertNil(backend.localContent)
        XCTAssertTrue(backend.chats.syncsRemoteHistory)
    }
    #endif

    // MARK: - Capabilities follow services (C3)

    /// Every control flag is true exactly when the service behind it exists, for every backend shape.
    func testCapabilitiesMatchTheServicesBehindThem() {
        var backends: [any Backend] = [SampleBackend(onlyRealServices: false), SampleBackend(onlyRealServices: true)]
        #if DEBUG
        backends.append(CoreBackend.byoDemo(mode: "menu"))
        #endif
        for backend in backends {
            let caps = Capabilities(backend)
            let name = String(describing: type(of: backend))
            XCTAssertEqual(caps.computerActions, backend.admin != nil, name)
            XCTAssertEqual(caps.createComputer, backend.provisioning != nil, name)
            XCTAssertEqual(caps.chatEdits, backend.chatEditing != nil, name)
            XCTAssertEqual(caps.terminal, backend.terminal != nil, name)
            XCTAssertEqual(caps.remoteFiles, backend.files != nil, name)
            XCTAssertEqual(caps.liveScreen, backend.screen != nil, name)
            XCTAssertEqual(caps.cloudAgents, backend.agents != nil, name)
            XCTAssertEqual(caps.localFiles, backend.localContent != nil, name)
            XCTAssertEqual(caps.attachments, backend.chats.acceptsAttachments, name)
        }

        let full = Capabilities(SampleBackend(onlyRealServices: false))
        XCTAssertTrue(full.computerActions && full.createComputer && full.chatEdits && full.terminal && full.attachments)
        let realOnly = Capabilities(SampleBackend(onlyRealServices: true))
        XCTAssertFalse(realOnly.computerActions || realOnly.createComputer || realOnly.chatEdits || realOnly.terminal)
        XCTAssertFalse(realOnly.attachments)
        XCTAssertTrue(realOnly.localFiles)
    }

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

    func testGenericRemoteActivityHasNoApprovalAuthority() throws {
        // Wire shape of the APNs liveactivity content-state. No request ID,
        // command or decision can be recovered from a generic attention hint.
        let payload = Data(#"{"state":"approval","title":"PuppyOne","step":"An Agent needs your attention.","startedAt":123}"#.utf8)
        let state = try JSONDecoder().decode(AgentActivityAttributes.ContentState.self, from: payload)
        XCTAssertNil(state.requestId)
        XCTAssertNil(state.command)
        XCTAssertEqual(state.startedAt.timeIntervalSinceReferenceDate, 123)
    }

    func testAnOldActivityCannotResolveTheReplacementRequest() async {
        let store = AppStore.sample()
        let current = store.directory.chat("c3")?.approvalId
        XCTAssertNotNil(current)
        store.decide("c3", .once, requestId: "an-earlier-request")
        await store.chats(for: "c3")?.refreshChatAsync("c3")
        XCTAssertEqual(store.directory.chat("c3")?.approvalId, current)
        XCTAssertEqual(store.directory.chat("c3")?.st, .approval)
    }

    func testSampleApprovalAllowsAndDeniesWithRealApprovalId() async {
        let storeAllow = AppStore.sample()
        XCTAssertNotNil(storeAllow.directory.chat("c3")?.approvalId)
        storeAllow.decide("c3", .once)
        await storeAllow.chats(for: "c3")?.refreshChatAsync("c3")
        XCTAssertEqual(storeAllow.directory.chat("c3")?.st, .working)
        XCTAssertNil(storeAllow.directory.chat("c3")?.turns.last?.ask)

        let storeDeny = AppStore.sample()
        XCTAssertNotNil(storeDeny.directory.chat("c3")?.approvalId)
        storeDeny.decide("c3", .deny)
        await storeDeny.chats(for: "c3")?.refreshChatAsync("c3")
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
            turns: [Turn(u: "Still running", startedAt: nil)],
            sessionId: "s1"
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
            SessionInfo(id: "s1", computerId: "c1", title: "Fetched Title", agentId: "puppy", ownerName: nil, updatedAt: "2026-12-10T01:00:00Z", shared: false),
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

        XCTAssertEqual(merged.compactMap(\.sessionId), ["s2", "s1", "s3"])
        XCTAssertTrue(merged[0] === localChat)
        XCTAssertTrue(merged[1] === openChat)
        XCTAssertNotEqual(merged[2].id, "s3")
        XCTAssertEqual(merged[1].turns.count, 1)
        XCTAssertEqual(merged[1].t, "Fetched Title")
        let afterDeletion = ChatModel.mergeSessions(
            computerId: "c1", rows: [], existing: merged,
            byId: Dictionary(uniqueKeysWithValues: merged.map { ($0.id, $0) }),
            openIds: ["s1"], computerName: "Box"
        )
        XCTAssertEqual(afterDeletion.map(\.id), ["s1"])
    }

    /// Undated chats (new drafts) all sort as "now" and must keep their order, merge after merge.
    func testMergeSessionsKeepsUndatedChatsInTheirOrder() {
        let drafts = (1...6).map { i in
            ChatModel(id: "new-\(i)", c: "c1", a: "claude", t: "Draft \(i)", tm: "Now", st: .draft, turns: [])
        }
        // A dated session from the past sorts after the drafts.
        let row = SessionInfo(id: "s1", computerId: "c1", title: "Dated", agentId: "claude", ownerName: nil,
                              updatedAt: "2020-01-01T00:00:00Z", shared: false)
        var current = drafts
        for _ in 0..<20 {
            current = ChatModel.mergeSessions(
                computerId: "c1",
                rows: [row],
                existing: current,
                byId: Dictionary(uniqueKeysWithValues: current.map { ($0.id, $0) }),
                openIds: [],
                computerName: "Box"
            )
            XCTAssertEqual(current.dropLast().map(\.id), drafts.map(\.id))
            XCTAssertEqual(current.last?.sessionId, "s1")
        }
    }

    func testMergeSessionsReusesExistingChatModelIdentityAndPreservesExpandedSteps() {
        let rows1 = [
            SessionInfo(id: "s1", computerId: "c1", title: "Initial Title", agentId: "puppy", ownerName: nil, updatedAt: "2026-12-10T01:00:00Z", shared: false),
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
        XCTAssertEqual(first.compactMap(\.sessionId), ["s2", "s1"])
        first[1].toggleStep("0:0")
        first[1].toggleStep("0:2")

        let rows2 = [
            SessionInfo(id: "s1", computerId: "c1", title: "Updated Title", agentId: "puppy", ownerName: nil, updatedAt: "2026-12-10T01:00:00Z", shared: false),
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
            SessionInfo(id: "sess-b", computerId: "todo", title: "Older Chat", agentId: "puppy", ownerName: nil, updatedAt: "2026-12-10T00:30:00Z", shared: false),
        ]
        store.backendDidUpdateSessions(computerId: "todo", sessions: rows)
        guard let chatA = store.directory.chats(on: "todo").first(where: { $0.sessionId == "sess-a" }) else {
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
        XCTAssertTrue(store.directory.chat(chatA.id) === chatA)
    }

    // MARK: - StressChatHandle & Signpost Stats (B3)

    #if DEBUG
    func testStressChatHandleSynthesizesLongChatAndReusesUnchangedTurns() async {
        let handle = StressChatHandle(title: "Long Chat", completedTurnCount: 51)
        let snap1 = await handle.snapshot()
        XCTAssertEqual(snap1.turns.count, 52)
        XCTAssertFalse(snap1.turns[0].mdBlocks.isEmpty)

        handle.appendCharacter("A")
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
        first.lastComputer = "todo"

        let reloaded = Preferences(defaults: defaults)
        XCTAssertEqual(reloaded.appearance, .dark)
        XCTAssertFalse(reloaded.notifyFinish)
        XCTAssertFalse(reloaded.notifyNeedsMe)
        XCTAssertTrue(reloaded.notifySleepWake)
        XCTAssertFalse(reloaded.askBeforeCommands)
        XCTAssertEqual(reloaded.lastComputer, "todo")
    }

    func testNavigatorTracksRoutesSheetsAndReset() {
        let store = AppStore.sample()
        let nav = store.navigator
        nav.openComputer("todo", tab: .screen)
        nav.startNewChat("todo", folder: "docs", text: "Hello")
        store.toggleInput("todo")
        nav.islandExpanded = true

        XCTAssertEqual(nav.computerTab["todo"], .screen)
        XCTAssertEqual(nav.path, [.computer("todo")])
        XCTAssertTrue(nav.showNewChat)
        XCTAssertEqual(nav.newChatPlace, Place(cid: "todo", folder: "docs"))
        XCTAssertEqual(nav.newChatText, "Hello")
        XCTAssertTrue(store.inputEnabled("todo"))

        nav.reset()
        XCTAssertTrue(nav.path.isEmpty)
        XCTAssertFalse(nav.showNewChat)
        XCTAssertNil(nav.newChatPlace)
        XCTAssertEqual(nav.newChatText, "")
        XCTAssertFalse(nav.islandExpanded)
        XCTAssertFalse(store.inputEnabled("todo"))
    }
}
