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
            status: queued ? "queued" : (running ? "running" : "completed"),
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

        let waiting = makeTurnInfo(id: "t1", prompt: "Next", answer: "", queued: true)
        let queued = cache.merge(turns: [t0, waiting], pendingPrompt: "Next", approval: approval)
        XCTAssertEqual(queued.count, 2)
        XCTAssertEqual(queued.first?.ask?.cmd, "git push")
        XCTAssertNil(queued.last?.ask)
        XCTAssertEqual(queued.last?.queued, true)
        XCTAssertNil(queued.last?.live)
        let model = ChatModel(id: "c", c: "pc", a: "codex", t: "Test", tm: "", st: .approval, turns: queued)
        XCTAssertTrue(model.previewText.contains("git push"))
        XCTAssertEqual(model.activityDigest.approvalCmd, "git push")
        model.st = .queued
        model.recomputePreview(computerName: "Host")
        XCTAssertEqual(model.previewText, String(localized: "Waiting"))
        XCTAssertNil(model.activityDigest.approvalCmd)

        let cleared = cache.merge(turns: [t0], pendingPrompt: nil, approval: nil)
        XCTAssertNil(cleared.last?.ask)
    }

    // MARK: - Presence Cache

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
