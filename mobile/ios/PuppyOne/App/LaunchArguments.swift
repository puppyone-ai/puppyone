#if DEBUG
import SwiftUI

extension RootView {
    /// `-PuppyOneOpen comp:todo,chat:c2` walks into those pages at launch (screenshots without tapping).
    func openFromLaunchArguments() async {
        let args = ProcessInfo.processInfo.arguments
        guard let i = args.firstIndex(of: "-PuppyOneOpen"), i + 1 < args.count else { return }
        try? await Task.sleep(for: .seconds(1.2))
        for step in args[i + 1].split(separator: ",") {
            let kv = step.split(separator: ":", maxSplits: 1).map(String.init)
            guard kv.count == 2 else { continue }
            switch kv[0] {
            case "comp": store.path.append(.computer(kv[1]))
            case "chat": store.path.append(.chat(kv[1]))
            case "files": store.computerTab[kv[1]] = .files; store.path.append(.computerDetails(kv[1]))
            case "screen": store.computerTab[kv[1]] = .screen; store.path.append(.computerDetails(kv[1]))
            case "settings": store.computerTab[kv[1]] = .settings; store.path.append(.computerDetails(kv[1]))
            case "new": store.startNewChat(kv[1], folder: nil)
            default: continue
            }
            try? await Task.sleep(for: .seconds(0.9))
        }
    }
}
#endif
