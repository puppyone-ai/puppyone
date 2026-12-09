#if DEBUG
import Foundation
import os

/// Debug-only streaming stress generator (`-PuppyOneStress <chatId>`, optional `-PuppyOneLongChat <turns>`).
/// Drives `StressChatHandle` → `backendDidChangeChat(immediate: false)` → 50ms `Coalescer` →
/// off-main-thread `TurnCache.merge` → `@MainActor` `AppStore.applySnapshot` at 30 Hz for 10 seconds,
/// emitting `os_signpost` intervals and logging p50 / p95 durations at completion.
@MainActor
enum StressFeed {
    private static let log = OSLog(subsystem: "ai.puppyone.mobile", category: "stress")
    private static let chars = Array("正在生成每周训练量统计页面并核对最近八周的记录数据与图表布局。")

    static var targetChatId: String? {
        let args = ProcessInfo.processInfo.arguments
        guard let i = args.firstIndex(of: "-PuppyOneStress"), i + 1 < args.count else { return nil }
        let value = args[i + 1].trimmingCharacters(in: .whitespacesAndNewlines)
        return value.isEmpty || value.hasPrefix("-") ? nil : value
    }

    static var longChatCompletedTurns: Int {
        let args = ProcessInfo.processInfo.arguments
        guard let i = args.firstIndex(of: "-PuppyOneLongChat"), i + 1 < args.count,
              let count = Int(args[i + 1]), count >= 1 else {
            return 1
        }
        return count
    }

    static func start(on store: AppStore) {
        guard let chatId = targetChatId, let ch = store.directory.chat(chatId) else { return }
        let completedCount = longChatCompletedTurns
        let handle = StressChatHandle(title: ch.t, completedTurnCount: completedCount)
        store.open[chatId] = handle

        Task { @MainActor in
            // Load initial turns through the real handle before navigation opens ChatView.
            await store.refreshChatAsync(chatId)
            // Wait for `-PuppyOneOpen` navigation and initial layout to settle before streaming.
            try? await Task.sleep(for: .seconds(completedCount > 10 ? 5 : 4))

            SignpostCollector.begin()
            os_log(
                "%{public}@",
                log: log,
                type: .default,
                "[stress] start chat=\(chatId) completedTurns=\(completedCount) rate=30hz duration=10s"
            )
            let totalTicks = 300
            let intervalNs: UInt64 = 33_333_333
            for tick in 0..<totalTicks {
                let chChar = chars[tick % chars.count]
                await handle.appendCharacter(chChar)
                store.backendDidChangeChat(chatId, immediate: false)
                try? await Task.sleep(nanoseconds: intervalNs)
            }
            // Wait for final coalesced refresh to finish applying.
            try? await Task.sleep(for: .milliseconds(150))
            let summary = SignpostCollector.finish()
            let main = summary[.mainRefresh] ?? LatencySummary(count: 0, p50Ms: 0, p95Ms: 0, maxMs: 0)
            let apply = summary[.chatApply] ?? LatencySummary(count: 0, p50Ms: 0, p95Ms: 0, maxMs: 0)
            let merge = summary[.turnMerge] ?? LatencySummary(count: 0, p50Ms: 0, p95Ms: 0, maxMs: 0)
            let read = summary[.bridgeRead] ?? LatencySummary(count: 0, p50Ms: 0, p95Ms: 0, maxMs: 0)
            let timingLine = String(
                format: "[stress] end chat=%@ ticks=%d refreshes=%d main_p50=%.3fms main_p95=%.3fms main_max=%.3fms apply_p50=%.3fms apply_p95=%.3fms merge_p50=%.3fms merge_p95=%.3fms read_p50=%.3fms read_p95=%.3fms",
                chatId, totalTicks, main.count,
                main.p50Ms, main.p95Ms, main.maxMs,
                apply.p50Ms, apply.p95Ms,
                merge.p50Ms, merge.p95Ms,
                read.p50Ms, read.p95Ms
            )
            os_log("%{public}@", log: log, type: .default, timingLine)
        }
    }
}
#endif
