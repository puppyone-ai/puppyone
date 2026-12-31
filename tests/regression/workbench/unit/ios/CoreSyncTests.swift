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

        // Yield instead of sleeping between triggers: on a loaded machine ten 3 ms sleeps can outlast
        // the 50 ms window and legitimately fire twice.
        for _ in 0..<10 {
            coalescer.schedule("chat-1")
            await Task.yield()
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

    private func makeTurnInfo(id: String, prompt: String, answer: String, running: Bool = false, queued: Bool = false) -> TurnInfo {
        TurnInfo(
            id: id,
            prompt: prompt,
            sender: nil,
            steps: [],
            answer: answer,
            answerBlocks: [],
            running: running,
            queued: queued,
            status: queued ? "queued" : (running ? "running" : "completed"),
            startedAtMs: 1_700_000_000_000,
            durationMs: running ? nil : 1_200
        )
    }

    func testTurnCacheReusesUnchangedTurnWithoutReconverting() {
        var cache = TurnCache()
        var convertedIds: [String] = []
        let t0 = makeTurnInfo(id: "t0", prompt: "First", answer: "Done")

        let first = cache.merge(turns: [t0], outgoing: nil, approval: nil, convert: { info in
            convertedIds.append(info.id)
            return Turn(core: info)
        })
        let second = cache.merge(turns: [t0], outgoing: nil, approval: nil, convert: { info in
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

        let first = cache.merge(turns: [t0, t1a], outgoing: nil, approval: nil, convert: { info in
            convertedIds.append(info.id)
            return Turn(core: info)
        })
        convertedIds.removeAll()

        let second = cache.merge(turns: [t0, t1b], outgoing: nil, approval: nil, convert: { info in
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
        let pending = OutgoingInfo(id: "pending:first", prompt: "Run tests", delivery: .sending, retryId: nil)

        let first = cache.merge(turns: [], outgoing: pending, approval: nil, now: { fixedNow })
        let second = cache.merge(
            turns: [],
            outgoing: pending,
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
            turnId: "t0",
            actionId: "req-1",
            title: "Run command",
            command: "git push",
            cwd: nil,
            reason: "Publish branch",
            canAllowOnce: true,
            canDeny: true,
            canAllowAlways: true,
            resolving: false
        )

        let withApproval = cache.merge(turns: [t0], outgoing: nil, approval: approval)
        XCTAssertEqual(withApproval.last?.ask?.cmd, "git push")

        let waiting = makeTurnInfo(id: "t1", prompt: "Next", answer: "", queued: true)
        let queued = cache.merge(turns: [t0, waiting], outgoing: nil, approval: approval)
        XCTAssertEqual(queued.count, 2)
        XCTAssertEqual(queued.first?.ask?.cmd, "git push")
        XCTAssertNil(queued.last?.ask)
        XCTAssertEqual(queued.last?.queued, true)
        XCTAssertNil(queued.last?.live)
        let model = ChatModel(id: "c", c: "pc", a: "codex", t: "Test", tm: "", st: .approval, turns: queued,
                              approvalId: approval.actionId, activityRowId: approval.turnId)
        XCTAssertTrue(model.previewText.contains("git push"))
        XCTAssertEqual(model.activityDigest.approvalCmd, "git push")
        model.st = .queued
        model.activityRowId = waiting.id
        model.recomputePreview(computerName: "Host")
        XCTAssertEqual(model.previewText, String(localized: "Waiting"))
        XCTAssertNil(model.activityDigest.approvalCmd)

        let cleared = cache.merge(turns: [t0], outgoing: nil, approval: nil)
        XCTAssertNil(cleared.last?.ask)
    }

    func testSharedChatFixtureKeepsAnIdenticalPromptAndScopesActionsToTheirTurn() throws {
        struct Fixture: Decodable {
            struct Row: Decodable {
                var id, prompt: String
                var running, queued: Bool
            }
            struct Approval: Decodable {
                var turnId, actionId, title: String
                var canAllowOnce, canAllowAlways, canDeny, resolving: Bool
            }
            struct Outgoing: Decodable { var id, prompt: String }
            var turns: [Row]
            var approval: Approval
            var outgoing: Outgoing
            var activityRowId: String
            var expectedRowIds: [String]
        }
        let url = try XCTUnwrap(Bundle(for: Self.self).url(forResource: "mobile-chat", withExtension: "json"))
        let f = try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: url))
        let rows = f.turns.map { makeTurnInfo(id: $0.id, prompt: $0.prompt, answer: "", running: $0.running, queued: $0.queued) }
        let a = f.approval
        var approval = ApprovalInfo(turnId: a.turnId, actionId: a.actionId, title: a.title,
                                    command: nil, cwd: nil, reason: nil, canAllowOnce: a.canAllowOnce,
                                    canDeny: a.canDeny, canAllowAlways: a.canAllowAlways, resolving: a.resolving)
        let out = OutgoingInfo(id: f.outgoing.id, prompt: f.outgoing.prompt, delivery: .sending, retryId: nil)
        var cache = TurnCache()
        let initial = cache.merge(turns: rows, outgoing: out, approval: approval)
        XCTAssertEqual(initial.map(\.id), f.expectedRowIds)
        let chat = ChatModel(id: "c", c: "pc", a: "codex", t: "Test", tm: "", st: .approval, turns: initial,
                             approvalId: a.actionId, activityRowId: f.activityRowId)
        XCTAssertEqual(chat.activityDigest.approvalCmd, a.title)
        XCTAssertTrue(chat.approvalActions?.permits(.once) == true)
        chat.readOnly = true
        XCTAssertNil(chat.approvalActions)
        chat.readOnly = false
        chat.directoryOnly = true
        XCTAssertNil(chat.activityTurn)
        XCTAssertNil(chat.approvalActions)
        XCTAssertEqual(initial.first?.ask?.cmd, a.title)
        XCTAssertTrue(initial[1].queued)
        XCTAssertNil(initial[1].ask)
        XCTAssertNil(initial[2].ask)
        XCTAssertEqual(initial.first?.ask?.actions.permits(.always), false)
        XCTAssertEqual(initial.first?.ask?.actions.permits(.deny), true)
        approval.resolving = true
        let patch = cache.merge(turns: rows.reversed(), outgoing: nil, approval: approval)
        XCTAssertEqual(patch.last?.ask?.actions.permits(.once), false)
        XCTAssertNil(patch.first?.ask)
        let deleted = cache.merge(turns: [rows[1]], outgoing: nil, approval: approval)
        XCTAssertNil(deleted.first?.ask)
    }

    // MARK: - Presence Cache

    func testPresenceAndChatUseTheProjectedRowEvenWhenAQueuedRowFollows() {
        let computer = Computer(id: "pc", name: "Studio", shape: "monitor", color: "#000000",
                                kind: "cloud", status: .running, folders: [])
        var running = Turn(u: "Build", steps: [Step(k: .run, v: "Running", o: "checks")])
        running.ask = Ask(cmd: "Deploy", d: "Review")
        var queued = Turn(u: "Later", steps: [Step(k: .run, v: "Wrong", o: "row")])
        queued.queued = true
        let chat = ChatModel(id: "c", c: computer.id, a: "codex", t: "Test", tm: "", st: .approval,
                             turns: [running, queued], approvalId: "act", activityRowId: running.id)
        let directory = ChatDirectory(computers: [computer], chats: [chat], folded: [])
        directory.recomputePresence { _ in true }
        XCTAssertEqual(directory.presence[computer.id]?.approvalCommand, "Deploy")
        chat.st = .working
        directory.recomputePresence { _ in false }
        XCTAssertEqual(directory.presence[computer.id]?.workingStep, "Running checks")
        chat.activityRowId = nil
        directory.recomputePresence { _ in false }
        XCTAssertNil(chat.activityTurn)
        XCTAssertEqual(directory.presence[computer.id]?.workingStep, "Test")
    }

    func testPresenceCacheReflectsWorkingApprovalAndSleepTransitions() async {
        let store = AppStore.sample()
        XCTAssertEqual(store.directory.presence["todo"]?.tone, .live)
        XCTAssertEqual(store.directory.presence["mac"]?.tone, .need)
        XCTAssertEqual(store.directory.presence["bondi"]?.tone, .asleep)

        store.backend.admin?.sleep(computerId: "todo")
        // Working chat takes precedence over asleep unless computer is waking/restarting/creating,
        // while stopping the working chat exposes asleep.
        store.chats(for: "c2")?.stop("c2")
        await store.chats(for: "c2")?.refreshChatAsync("c2")
        XCTAssertEqual(store.directory.presence["todo"]?.tone, .asleep)
        XCTAssertFalse(store.directory.isBusy("todo"))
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
            last: true,
            waiting: false,
            reaching: nil,
            agent: .claude,
            computerId: "todo",
            computerName: "My Todo",
            stamp: nil,
            expandedSteps: ["0:0"],
            onToggleStep: { _ in },
            onOpenDiff: { _, _, _ in }
        )
        let v1Same = TurnView(
            turn: t1,
            index: 0,
            live: false,
            last: true,
            waiting: false,
            reaching: nil,
            agent: .claude,
            computerId: "todo",
            computerName: "My Todo",
            stamp: nil,
            expandedSteps: ["0:0"],
            onToggleStep: { _ in },
            onOpenDiff: { _, _, _ in }
        )
        let v2ChangedTurn = TurnView(
            turn: t2,
            index: 0,
            live: false,
            last: true,
            waiting: false,
            reaching: nil,
            agent: .claude,
            computerId: "todo",
            computerName: "My Todo",
            stamp: nil,
            expandedSteps: ["0:0"],
            onToggleStep: { _ in },
            onOpenDiff: { _, _, _ in }
        )
        let v2ChangedExpanded = TurnView(
            turn: t1,
            index: 0,
            live: false,
            last: true,
            waiting: false,
            reaching: nil,
            agent: .claude,
            computerId: "todo",
            computerName: "My Todo",
            stamp: nil,
            expandedSteps: [],
            onToggleStep: { _ in },
            onOpenDiff: { _, _, _ in }
        )

        var v2ChangedStamp = v1
        v2ChangedStamp.stamp = "Yesterday 21:04"

        XCTAssertEqual(v1, v1Same)
        XCTAssertNotEqual(v1, v2ChangedTurn)
        XCTAssertNotEqual(v1, v2ChangedExpanded)
        XCTAssertNotEqual(v1, v2ChangedStamp)
    }
}
