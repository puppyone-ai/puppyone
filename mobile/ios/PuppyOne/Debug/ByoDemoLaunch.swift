#if DEBUG
import Foundation

enum ByoDemoLaunch {
    static let computerId = "demo-studio"

    /// Parses `-PuppyOneByoDemo <menu|waking|device-code>` (or `=...`) from launch args.
    static var mode: String? {
        let args = ProcessInfo.processInfo.arguments
        if let idx = args.firstIndex(of: "-PuppyOneByoDemo"), idx + 1 < args.count {
            let value = args[idx + 1].trimmingCharacters(in: .whitespacesAndNewlines)
            if !value.isEmpty && !value.hasPrefix("-") { return value }
        }
        for arg in args where arg.hasPrefix("-PuppyOneByoDemo=") {
            let value = String(arg.dropFirst("-PuppyOneByoDemo=".count))
                .trimmingCharacters(in: .whitespacesAndNewlines)
            if !value.isEmpty { return value }
        }
        return nil
    }
}
#endif
