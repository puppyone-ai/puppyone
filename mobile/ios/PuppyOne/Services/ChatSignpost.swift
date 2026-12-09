import Foundation
import os

/// Emits `os_signpost` intervals along the chat refresh pipeline so both Instruments
/// (including Release builds on physical devices) and DEBUG stress runs can quantify latency.
enum ChatSignpost {
    static let log = OSLog(subsystem: "ai.puppyone.mobile", category: "chat")
    static let signposter = OSSignposter(logHandle: log)

    static func measureBridgeRead<T>(_ body: () -> T) -> T {
        let state = signposter.beginInterval("bridge.read")
        #if DEBUG
        let start = ContinuousClock.now
        #endif
        let result = body()
        #if DEBUG
        SignpostCollector.record(stage: .bridgeRead, duration: start.duration(to: .now))
        #endif
        signposter.endInterval("bridge.read", state)
        return result
    }

    static func measureTurnMerge<T>(_ body: () -> T) -> T {
        let state = signposter.beginInterval("turncache.merge")
        #if DEBUG
        let start = ContinuousClock.now
        #endif
        let result = body()
        #if DEBUG
        SignpostCollector.record(stage: .turnMerge, duration: start.duration(to: .now))
        #endif
        signposter.endInterval("turncache.merge", state)
        return result
    }

    @MainActor
    static func measureChatApply<T>(_ body: () -> T) -> T {
        let state = signposter.beginInterval("chat.apply")
        #if DEBUG
        let start = ContinuousClock.now
        #endif
        let result = body()
        #if DEBUG
        SignpostCollector.record(stage: .chatApply, duration: start.duration(to: .now))
        #endif
        signposter.endInterval("chat.apply", state)
        return result
    }

    /// A finished read whose result was dropped (the chat closed or the account signed out meanwhile).
    static func snapshotDiscarded() {
        signposter.emitEvent("snapshot.discarded")
        #if DEBUG
        SignpostCollector.count(.discarded)
        #endif
    }

    @MainActor
    static func measureMainRefresh<T>(_ body: () -> T) -> T {
        let state = signposter.beginInterval("main.refresh")
        #if DEBUG
        let start = ContinuousClock.now
        #endif
        let result = body()
        #if DEBUG
        SignpostCollector.record(stage: .mainRefresh, duration: start.duration(to: .now))
        #endif
        signposter.endInterval("main.refresh", state)
        return result
    }
}

#if DEBUG
enum SignpostStage: String, CaseIterable, Sendable {
    case bridgeRead = "read"
    case turnMerge = "merge"
    case chatApply = "apply"
    case mainRefresh = "main"
    /// From a change event at the bridge to the moment its snapshot is applied on the main actor.
    case eventToScreen = "latency"
}

struct LatencySummary: Equatable, Sendable {
    var count: Int
    var p50Ms: Double
    var p95Ms: Double
    var maxMs: Double

    static func compute(samplesMs: [Double]) -> LatencySummary {
        guard !samplesMs.isEmpty else {
            return LatencySummary(count: 0, p50Ms: 0, p95Ms: 0, maxMs: 0)
        }
        let sorted = samplesMs.sorted()
        let p50 = percentile(sorted, 0.50)
        let p95 = percentile(sorted, 0.95)
        return LatencySummary(count: sorted.count, p50Ms: p50, p95Ms: p95, maxMs: sorted.last ?? 0)
    }

    private static func percentile(_ sorted: [Double], _ p: Double) -> Double {
        let idx = min(sorted.count - 1, max(0, Int(ceil(Double(sorted.count) * p)) - 1))
        return sorted[idx]
    }
}

enum SignpostCounter: String, CaseIterable, Sendable {
    case discarded
}

/// Thread-safe collector active only while a DEBUG stress run is recording.
enum SignpostCollector {
    private struct State: Sendable {
        var active = false
        var samples: [SignpostStage: [Double]] = [:]
        var counts: [SignpostCounter: Int] = [:]
    }

    private static let lock = OSAllocatedUnfairLock(initialState: State())

    static func begin() {
        lock.withLock { state in
            state.active = true
            state.samples.removeAll()
            state.counts.removeAll()
        }
    }

    static func count(_ counter: SignpostCounter) {
        lock.withLock { state in
            guard state.active else { return }
            state.counts[counter, default: 0] += 1
        }
    }

    /// Counter values since `begin()`; read before `finish()`.
    static func counts() -> [SignpostCounter: Int] {
        lock.withLock { $0.counts }
    }

    static func record(stage: SignpostStage, duration: Duration) {
        let components = duration.components
        let ms = Double(components.seconds) * 1000.0 + Double(components.attoseconds) / 1e15
        lock.withLock { state in
            guard state.active else { return }
            state.samples[stage, default: []].append(ms)
        }
    }

    static func finish() -> [SignpostStage: LatencySummary] {
        let snapshot = lock.withLock { state -> [SignpostStage: [Double]] in
            state.active = false
            let out = state.samples
            state.samples.removeAll()
            return out
        }
        var result: [SignpostStage: LatencySummary] = [:]
        for stage in SignpostStage.allCases {
            result[stage] = LatencySummary.compute(samplesMs: snapshot[stage] ?? [])
        }
        return result
    }
}
#endif
