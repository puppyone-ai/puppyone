#if DEBUG
import Foundation
import os

/// Debug-only streaming stress generator (`-PuppyOneStress <chatId>`, optional `-PuppyOneLongChat <turns>`
/// and `-PuppyOneStressReadDelayMs <ms>`).
/// Drives `StressChatHandle` → `backendDidChangeChat(immediate: false)` → 50ms `Coalescer` →
/// single-flight off-main read (re-parsing every turn, like po-mobile) → `TurnCache.merge` →
/// `@MainActor` `WorkspaceChats.applySnapshot` at 30 Hz for 10 seconds, then logs p50 / p95 per stage,
/// the number of reads, discarded snapshots, and the event-to-screen latency.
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

    static var readDelayMs: Int {
        let args = ProcessInfo.processInfo.arguments
        guard let i = args.firstIndex(of: "-PuppyOneStressReadDelayMs"), i + 1 < args.count,
              let ms = Int(args[i + 1]), ms > 0 else {
            return 0
        }
        return ms
    }

    static func start(on store: AppStore) {
        guard let chatId = targetChatId, let ch = store.directory.chat(chatId) else { return }
        let completedCount = longChatCompletedTurns
        let delayMs = readDelayMs
        let handle = StressChatHandle(title: ch.t, completedTurnCount: completedCount, readDelay: .milliseconds(delayMs))
        store.chats(for: chatId)?.open[chatId] = handle

        Task { @MainActor in
            // Load initial turns through the real handle before navigation opens ChatView.
            await store.chats(for: chatId)?.refreshChatAsync(chatId)
            // Wait for `-PuppyOneOpen` navigation and initial layout to settle before streaming.
            try? await Task.sleep(for: .seconds(completedCount > 10 ? 5 : 4))

            SignpostCollector.begin()
            os_log(
                "%{public}@",
                log: log,
                type: .default,
                "[stress] start chat=\(chatId) completedTurns=\(completedCount) readDelay=\(delayMs)ms rate=30hz duration=10s"
            )
            let readsBefore = handle.reads
            let totalTicks = 300
            let intervalNs: UInt64 = 33_333_333
            for tick in 0..<totalTicks {
                let chChar = chars[tick % chars.count]
                handle.appendCharacter(chChar)
                store.backendDidChangeChat(chatId, immediate: false)
                try? await Task.sleep(nanoseconds: intervalNs)
            }
            // Let the last coalesced event's read finish (a slowed read can take two read times).
            try? await Task.sleep(for: .milliseconds(150 + 2 * delayMs))
            let counts = SignpostCollector.counts()
            let summary = SignpostCollector.finish()
            let reads = handle.reads - readsBefore
            let latency = summary[.eventToScreen] ?? LatencySummary(count: 0, p50Ms: 0, p95Ms: 0, maxMs: 0)
            let main = summary[.mainRefresh] ?? LatencySummary(count: 0, p50Ms: 0, p95Ms: 0, maxMs: 0)
            let apply = summary[.chatApply] ?? LatencySummary(count: 0, p50Ms: 0, p95Ms: 0, maxMs: 0)
            let merge = summary[.turnMerge] ?? LatencySummary(count: 0, p50Ms: 0, p95Ms: 0, maxMs: 0)
            let read = summary[.bridgeRead] ?? LatencySummary(count: 0, p50Ms: 0, p95Ms: 0, maxMs: 0)
            let timingLine = String(
                format: "[stress] end chat=%@ turns=%d readDelay=%dms ticks=%d reads=%d discarded=%d refreshes=%d "
                    + "main_p50=%.3fms main_p95=%.3fms main_max=%.3fms apply_p50=%.3fms apply_p95=%.3fms "
                    + "merge_p50=%.3fms merge_p95=%.3fms read_p50=%.3fms read_p95=%.3fms "
                    + "latency_p50=%.1fms latency_p95=%.1fms latency_max=%.1fms events_seen=%d",
                chatId, completedCount + 1, delayMs, totalTicks, reads, counts[.discarded] ?? 0, main.count,
                main.p50Ms, main.p95Ms, main.maxMs,
                apply.p50Ms, apply.p95Ms,
                merge.p50Ms, merge.p95Ms,
                read.p50Ms, read.p95Ms,
                latency.p50Ms, latency.p95Ms, latency.maxMs, latency.count
            )
            os_log("%{public}@", log: log, type: .default, timingLine)
        }
    }
}
#endif
