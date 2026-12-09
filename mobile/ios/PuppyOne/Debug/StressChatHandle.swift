#if DEBUG
import Foundation

/// Off-main-thread reader mirroring `CoreChatReader`: synthesizes `TurnInfo` payloads
/// and merges them through the real `TurnCache` on its own actor executor.
actor StressChatReader {
    private var turns: [TurnInfo]
    private var title: String
    private var turnCache = TurnCache()
    private var streamingAnswer: String
    private let streamingTurnId: String
    private let streamingStartedAtMs: Double

    init(title: String, completedTurnCount: Int) {
        self.title = title
        var initial: [TurnInfo] = []
        initial.reserveCapacity(completedTurnCount + 1)
        for i in 0..<completedTurnCount {
            let markdown = Self.richMarkdown(forTurn: i)
            let blocks = parseMarkdown(text: markdown)
            initial.append(
                TurnInfo(
                    id: "stress-turn-\(i)",
                    prompt: "请分析第 \(i + 1) 批性能指标并给出结构化报告",
                    sender: nil,
                    steps: [
                        StepInfo(
                            id: "stress-step-\(i)-0",
                            kind: .explore,
                            label: "Read",
                            summary: "metrics/batch_\(i + 1).csv",
                            output: "",
                            items: [],
                            running: false,
                            failed: false,
                            durationMs: 240
                        )
                    ],
                    answer: markdown,
                    answerBlocks: blocks,
                    running: false,
                    status: "completed",
                    startedAtMs: 1_700_000_000_000 + Double(i * 10_000),
                    durationMs: 2_400
                )
            )
        }
        self.streamingTurnId = "stress-turn-\(completedTurnCount)"
        self.streamingStartedAtMs = Date.now.timeIntervalSince1970 * 1000 - 30_000
        self.streamingAnswer = ""
        initial.append(
            TurnInfo(
                id: self.streamingTurnId,
                prompt: "把 csv.js 里的健身记录做成一个网页，按周画出训练量",
                sender: nil,
                steps: [
                    StepInfo(
                        id: "stress-live-step-0",
                        kind: .explore,
                        label: "Read",
                        summary: "csv.js",
                        output: "",
                        items: [],
                        running: false,
                        failed: false,
                        durationMs: 300
                    ),
                    StepInfo(
                        id: "stress-live-step-1",
                        kind: .run,
                        label: "Running",
                        summary: "npm run build",
                        output: "",
                        items: [],
                        running: true,
                        failed: false,
                        durationMs: nil
                    )
                ],
                answer: "",
                answerBlocks: [],
                running: true,
                status: "running",
                startedAtMs: self.streamingStartedAtMs,
                durationMs: nil
            )
        )
        self.turns = initial
    }

    func appendCharacter(_ ch: Character) {
        streamingAnswer.append(ch)
        guard !turns.isEmpty else { return }
        let last = turns.count - 1
        let parsed = parseMarkdown(text: streamingAnswer)
        turns[last] = TurnInfo(
            id: streamingTurnId,
            prompt: turns[last].prompt,
            sender: nil,
            steps: turns[last].steps,
            answer: streamingAnswer,
            answerBlocks: parsed,
            running: true,
            status: "running",
            startedAtMs: streamingStartedAtMs,
            durationMs: nil
        )
    }

    func readSnapshot() -> ChatSnapshot {
        dispatchPrecondition(condition: .notOnQueue(.main))
        let rawTurns = ChatSignpost.measureBridgeRead { turns }
        let merged = ChatSignpost.measureTurnMerge {
            turnCache.merge(turns: rawTurns, pendingPrompt: nil, approval: nil)
        }
        return ChatSnapshot(
            turns: merged,
            state: .working,
            sessionId: nil,
            title: title,
            timeLabel: "Now",
            approvalId: nil,
            canAllowAlways: true,
            teammate: false,
            error: nil
        )
    }

    private static func richMarkdown(forTurn index: Int) -> String {
        """
        ## Batch \(index + 1) Summary

        Analyzed **\(40 + index)** records in `metrics/batch_\(index + 1).csv` and cross-checked `core/session/src/lib.rs:\(10 + index)`.

        | Stage | p50 (ms) | p95 (ms) | Status |
        | :--- | ---: | ---: | :---: |
        | Bridge read | 1.2 | 2.8 | OK |
        | TurnCache merge | 0.1 | 0.3 | OK |
        | Main apply | 0.2 | 0.5 | OK |

        ```swift
        struct BatchMetrics_\(index) {
            let turnIndex = \(index)
            let checksum = \((index + 1) * 31)
            func isHealthy() -> Bool { checksum > 0 }
        }
        ```

        - [x] Verified unchanged turn reuse via `TurnCache`
        - [x] Confirmed `Equatable` short-circuit on `TurnView`
        """
    }
}

/// DEBUG-only `ChatHandle` that feeds synthetic `TurnInfo` through the real
/// off-main-thread `TurnCache.merge` → `Coalescer` → `AppStore.applySnapshot` pipeline.
@MainActor
final class StressChatHandle: ChatHandle {
    private let reader: StressChatReader

    init(title: String, completedTurnCount: Int) {
        self.reader = StressChatReader(title: title, completedTurnCount: completedTurnCount)
    }

    func appendCharacter(_ ch: Character) async {
        await reader.appendCharacter(ch)
    }

    func snapshot() async -> ChatSnapshot {
        await reader.readSnapshot()
    }

    func send(text: String, attachments: [String]) throws {}
    func stop() {}
    func approve(requestId: String, decision: Decision) {}
    func leave() {}
}
#endif
