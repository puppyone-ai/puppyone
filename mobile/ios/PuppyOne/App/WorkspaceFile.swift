import Foundation

extension Computer {
    /// Personal Files paths start with an opaque grant, not part of the Agent's path.
    /// Cloud Agents see the entire project; never turn a nested directory into a grant.
    func chatFile(_ path: [String]) -> (folder: String?, relativePath: String)? {
        guard !path.isEmpty, path.allSatisfy({ !$0.isEmpty && $0 != "." && $0 != ".." && !$0.contains("/") }) else { return nil }
        if isPersonalHost {
            guard path.count > 1, canSend(in: path.first), let root = path.first, folderLabels[root] != nil else { return nil }
            return (root, path.dropFirst().joined(separator: "/"))
        }
        let folder = path.count > 1 && folders.contains(path[0]) ? path[0] : validFolder(nil)
        return (folder, path.joined(separator: "/"))
    }
}

extension AppStore {
    func editWithAI(on source: Computer, path: [String]) {
        let cid = source.id
        guard signedIn, !signingOut, navigator.path.last == .file(cid, path),
              let current = directory.computer(cid), current.registration == source.registration,
              let file = current.chatFile(path) else { return }
        navigator.selectChatFolder(file.folder, on: current)
        let draft = navigator.draft(for: cid)
        if !draft.references.contains(file.relativePath) { draft.references.append(file.relativePath) }
        navigator.showFolder(Array(path.dropLast()), on: cid)
        navigator.selectTab(.chats, on: cid)
    }
}
