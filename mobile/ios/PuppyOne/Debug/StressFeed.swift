#if DEBUG
import Foundation
import os

/// Debug-only sample-mode streaming stress generator (`-PuppyOneStress <chatId>`).
/// Appends one character 30 times per second for 10 seconds to the target chat's last turn
/// through the same state mutation path as real updates.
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

    static func start(on store: Store) {
        guard let chatId = targetChatId else { return }
        // Keep working chats' clocks consistent without letting the sample script finish mid-stress.
        for i in store.chats.indices where store.chats[i].st == .working {
            let n = store.chats[i].turns.count - 1
            if n >= 0 {
                let total = store.chats[i].turns[n].total ?? 60
                store.chats[i].turns[n].startedAt = Date.now.addingTimeInterval(-total)
            }
        }
        // Ensure at least two turns exist so earlier vs last TurnView re-renders are both observable.
        if let i = store.chats.firstIndex(where: { $0.id == chatId }), store.chats[i].turns.count < 2 {
            var prior = Turn(
                u: "先看一下目录里有哪些文件",
                steps: [],
                a: [Block(t: "p", text: "目录里包含 `csv.js`、`page.js` 和 `我的健身.html`。")],
                tl: [],
                startedAt: nil
            )
            prior.worked = 2.4
            store.chats[i].turns.insert(prior, at: 0)
        }
        Task { @MainActor in
            // Wait for `-PuppyOneOpen` navigation to settle before streaming.
            try? await Task.sleep(for: .seconds(4))
            os_log("%{public}@", log: log, type: .default, "[stress] start chat=\(chatId) rate=30hz duration=10s")
            let totalTicks = 300
            let intervalNs: UInt64 = 33_333_333
            for tick in 0..<totalTicks {
                let ch = chars[tick % chars.count]
                if let i = store.chats.firstIndex(where: { $0.id == chatId }), !store.chats[i].turns.isEmpty {
                    let last = store.chats[i].turns.count - 1
                    if store.chats[i].turns[last].a.isEmpty {
                        store.chats[i].turns[last].a.append(Block(t: "p", text: String(ch)))
                    } else {
                        let bi = store.chats[i].turns[last].a.count - 1
                        store.chats[i].turns[last].a[bi].text.append(ch)
                    }
                }
                try? await Task.sleep(nanoseconds: intervalNs)
            }
            os_log("%{public}@", log: log, type: .default, "[stress] end chat=\(chatId) ticks=\(totalTicks)")
        }
    }
}
#endif
