#if DEBUG
import Foundation
import os

/// The "Rust side" of a stress chat: raw Markdown per turn plus the streaming answer, written by the
/// stress feed and read by `StressChatReader` from another thread, like `LiveChat` state.
final class StressSource: Sendable {
    struct Raw: Sendable {
        var completedAnswers: [String]
        var streamingAnswer: String
        var seq: Int
    }

    private struct State: Sendable {
        var raw: Raw
        var eventTimes: [Int: ContinuousClock.Instant] = [:]
    }

    private let state: OSAllocatedUnfairLock<State>

    init(completedTurnCount: Int) {
        let answers = (0..<completedTurnCount).map(StressSource.richMarkdown(forTurn:))
        state = OSAllocatedUnfairLock(initialState: State(raw: Raw(completedAnswers: answers, streamingAnswer: "", seq: 0)))
    }

    /// One streamed character: a change event at the bridge.
    func append(_ ch: Character) {
        let now = ContinuousClock.now
        state.withLock { state in
            state.raw.streamingAnswer.append(ch)
            state.raw.seq += 1
            state.eventTimes[state.raw.seq] = now
        }
    }

    func copy() -> Raw {
        state.withLock { $0.raw }
    }

    /// Removes and returns the times of events `after < seq <= upTo`.
    func takeEventTimes(after: Int, upTo: Int) -> [ContinuousClock.Instant] {
        guard upTo > after else { return [] }
        return state.withLock { state in
            (after + 1...upTo).compactMap { state.eventTimes.removeValue(forKey: $0) }
        }
    }

    static func richMarkdown(forTurn index: Int) -> String {
        """
        ## Batch \(index + 1) Summary

        Analyzed **\(40 + index)** records in `metrics/batch_\(index + 1).csv` and cross-checked `client/src/lib.rs:\(10 + index)`.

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

/// Off-main-thread reader mirroring `CoreChatReader`. Each read does what po-mobile does in every
/// `LiveChat.info()`: rebuild every turn and parse its Markdown again with core's parser. An optional
/// delay (`-PuppyOneStressReadDelayMs`) stands in for a slower phone.
actor StressChatReader {
    private let source: StressSource
    private let title: String
    private let readDelay: Duration
    private var turnCache = TurnCache()
    private let streamingStartedAtMs = Date.now.timeIntervalSince1970 * 1000 - 30_000

    init(source: StressSource, title: String, readDelay: Duration) {
        self.source = source
        self.title = title
        self.readDelay = readDelay
    }

    /// The snapshot plus the newest event it includes.
    func readSnapshot() -> (ChatSnapshot, Int) {
        dispatchPrecondition(condition: .notOnQueue(.main))
        let raw = source.copy()
        let rawTurns = ChatSignpost.measureBridgeRead {
            let turns = buildTurns(raw)
            if readDelay > .zero {
                // A blocking wait, like a slow synchronous FFI call.
                Thread.sleep(forTimeInterval: Double(readDelay.components.seconds)
                    + Double(readDelay.components.attoseconds) / 1e18)
            }
            return turns
        }
        let merged = ChatSignpost.measureTurnMerge {
            turnCache.merge(turns: rawTurns, outgoing: nil, approval: nil)
        }
        let snapshot = ChatSnapshot(
            turns: merged,
            state: .working,
            sessionId: nil,
            title: title,
            timeLabel: "Now",
            approvalId: nil,
            readOnly: false,
            error: nil,
            activityRowId: merged.last?.id
        )
        return (snapshot, raw.seq)
    }

    private func buildTurns(_ raw: StressSource.Raw) -> [TurnInfo] {
        var turns: [TurnInfo] = []
        turns.reserveCapacity(raw.completedAnswers.count + 1)
        for (i, answer) in raw.completedAnswers.enumerated() {
            turns.append(TurnInfo(
                id: "stress-turn-\(i)",
                prompt: "请分析第 \(i + 1) 批性能指标并给出结构化报告",
                sender: nil,
                steps: [StepInfo(
                    id: "stress-step-\(i)-0",
                    kind: .explore,
                    label: "Read",
                    summary: "metrics/batch_\(i + 1).csv",
                    output: "",
                    items: [],
                    running: false,
                    failed: false,
                    durationMs: 240
                )],
                answer: answer,
                answerBlocks: parseMarkdown(text: answer),
                running: false,
                queued: false,
                status: "completed",
                startedAtMs: 1_700_000_000_000 + Double(i * 10_000),
                durationMs: 2_400
            ))
        }
        turns.append(TurnInfo(
            id: "stress-turn-\(raw.completedAnswers.count)",
            prompt: "把 csv.js 里的健身记录做成一个网页，按周画出训练量",
            sender: nil,
            steps: [
                StepInfo(id: "stress-live-step-0", kind: .explore, label: "Read", summary: "csv.js",
                         output: "", items: [], running: false, failed: false, durationMs: 300),
                StepInfo(id: "stress-live-step-1", kind: .run, label: "Running", summary: "npm run build",
                         output: "", items: [], running: true, failed: false, durationMs: nil)
            ],
            answer: raw.streamingAnswer,
            answerBlocks: parseMarkdown(text: raw.streamingAnswer),
            running: true,
            queued: false,
            status: "running",
            startedAtMs: streamingStartedAtMs,
            durationMs: nil
        ))
        return turns
    }
}

/// DEBUG-only `ChatHandle` over a `StressSource`, read through the real off-main `TurnCache.merge` →
/// single-flight → `AppStore.applySnapshot` path. Records how long each event took to reach the screen.
@MainActor
final class StressChatHandle: ChatHandle {
    private let source: StressSource
    private let reader: StressChatReader
    private var lastSeenSeq = 0
    private(set) var reads = 0

    init(title: String, completedTurnCount: Int, readDelay: Duration = .zero) {
        source = StressSource(completedTurnCount: completedTurnCount)
        reader = StressChatReader(source: source, title: title, readDelay: readDelay)
    }

    func appendCharacter(_ ch: Character) {
        source.append(ch)
    }

    func snapshot() async -> ChatSnapshot {
        let (snapshot, seq) = await reader.readSnapshot()
        reads += 1
        // `applySnapshot` runs right after this returns, on the main actor, without suspending.
        let now = ContinuousClock.now
        for eventTime in source.takeEventTimes(after: lastSeenSeq, upTo: seq) {
            SignpostCollector.record(stage: .eventToScreen, duration: eventTime.duration(to: now))
        }
        lastSeenSeq = max(lastSeenSeq, seq)
        return snapshot
    }

    func send(text: String, attachments: [String]) throws {}
    func stop() {}
    func approve(requestId: String, decision: Decision) {}
    func leave() {}
}
#endif
