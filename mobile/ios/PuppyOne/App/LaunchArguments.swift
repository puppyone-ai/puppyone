#if DEBUG
import SwiftUI

extension RootView {
    /// `-PuppyOneOpen comp:todo,chat:c2` walks into those pages at launch (screenshots without tapping).
    /// Steps: `comp:` (its chats; `comp:+new` is a new cloud computer), `chat:`, `files:`, `screen:` (that tab), `settings:`,
    /// `history:`, `file:<cid>/<path>`, `folder:<cid>/<path>`, `diff:<cid>/<path>`, `new:` (a new chat on that computer).
    func openFromLaunchArguments() async {
        let args = ProcessInfo.processInfo.arguments
        guard let i = args.firstIndex(of: "-PuppyOneOpen"), i + 1 < args.count else { return }
        try? await Task.sleep(for: .seconds(1.2))
        for step in args[i + 1].split(separator: ",") {
            let kv = step.split(separator: ":", maxSplits: 1).map(String.init)
            guard kv.count == 2 else { continue }
            switch kv[0] {
            case "comp":
                if kv[1] == ComputerSwitcher.newComputer {
                    store.navigator.path.append(.newComputer)
                } else {
                    store.navigator.openComputer(kv[1])
                }
            case "chat":
                store.navigator.path.append(.chat(kv[1]))
            case "files":
                store.navigator.openComputer(kv[1], tab: .files)
            case "screen":
                store.navigator.openComputer(kv[1], tab: .screen)
            case "settings":
                store.navigator.path.append(.computerSettings(kv[1]))
            case "history":
                store.navigator.path.append(.history(kv[1]))
            case "file", "folder":
                // `file:todo/workspace/README.md`
                let parts = kv[1].split(separator: "/").map(String.init)
                guard let cid = parts.first else { continue }
                store.navigator.path.append(kv[0] == "file" ? .file(cid, Array(parts.dropFirst())) : .folder(cid, Array(parts.dropFirst())))
            case "diff":
                // `diff:mac/src/platform/windows.rs`: what the computer's latest version changed in that file.
                let parts = kv[1].split(separator: "/").map(String.init)
                guard let cid = parts.first else { continue }
                store.navigator.path.append(.diff(cid, nil, parts.dropFirst().joined(separator: "/")))
            case "new":
                store.navigator.startNewChat(kv[1], folder: nil)
            default:
                continue
            }
            try? await Task.sleep(for: .seconds(0.9))
        }
    }
}
#endif
