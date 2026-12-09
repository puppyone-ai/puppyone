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

        let store = AppStore(backend: backend)
        XCTAssertEqual(store.loadState, .ready)
        XCTAssertFalse(store.computers.isEmpty)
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
