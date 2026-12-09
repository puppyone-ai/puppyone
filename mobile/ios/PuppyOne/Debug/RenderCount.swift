#if DEBUG
import Foundation
import os

/// Debug-only view body evaluation counter. Enabled only when launch arguments include `-PuppyOneRenderLog`.
@MainActor
enum RenderCount {
    static let enabled = ProcessInfo.processInfo.arguments.contains("-PuppyOneRenderLog")
    private static let log = OSLog(subsystem: "ai.puppyone.mobile", category: "render")
    private static var counts: [String: Int] = [:]
    private static var timer: Timer?
    private static var second = 0

    static func tick(_ name: String) {
        guard enabled else { return }
        ensureTimer()
        counts[name, default: 0] += 1
    }

    private static func ensureTimer() {
        guard timer == nil else { return }
        let t = Timer(timeInterval: 1.0, repeats: true) { _ in
            Task { @MainActor in flush() }
        }
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    private static func flush() {
        second += 1
        let line: String
        if counts.isEmpty {
            line = "[render s=\(second)] idle"
        } else {
            let summary = counts.keys.sorted().map { "\($0)=\(counts[$0]!)" }.joined(separator: " ")
            line = "[render s=\(second)] \(summary)"
            counts.removeAll(keepingCapacity: true)
        }
        os_log("%{public}@", log: log, type: .default, line)
    }
}
#endif
