import Foundation

extension Computer {
    /// Personal Files paths start with an opaque grant, not part of the Agent's path.
    /// Cloud Agents see the entire project; never turn a nested directory into a grant.
    func chatFile(_ path: [String], folder: Bool = false) -> (folder: String?, relativePath: String?)? {
        guard !path.isEmpty, path.allSatisfy({ !$0.isEmpty && $0 != "." && $0 != ".." && !$0.contains("/") }) else { return nil }
        if isPersonalComputer {
            guard canSend(in: path.first), let root = path.first, folderLabels[root] != nil else { return nil }
            // The grant itself selects the workspace. Never send its ID as a mention.
            if path.count == 1 { return folder ? (root, nil) : nil }
            return (root, path.dropFirst().joined(separator: "/"))
        }
        let root = (folder || path.count > 1) && folders.contains(path[0]) ? path[0] : validFolder(nil)
        return (root, path.joined(separator: "/"))
    }
}

extension AppStore {
    func editWithAI(on source: Computer, path: [String], folder: Bool = false) {
        let cid = source.id
        let route = navigator.path.last
        if folder {
            let inline = route == .computer(cid) && navigator.computerTab[cid] == .files && navigator.filesPath[cid] == path
            guard inline || route == .folder(cid, path) else { return }
        } else {
            guard route == .file(cid, path) else { return }
        }
        guard signedIn, !signingOut, filesReady(cid),
              let current = directory.computer(cid), current.target == source.target,
              current.registration == source.registration, let file = current.chatFile(path, folder: folder)
        else { return }
        if let folder = file.folder, current.isPersonalComputer {
            guard source.agentAdmissions[folder] == current.agentAdmissions[folder],
                  source.readAdmissions[folder] == current.readAdmissions[folder] else { return }
        }
        let draft = workspace(cid).chats.draft
        draft.selectFolder(file.folder, on: current)
        if let relativePath = file.relativePath {
            if !draft.references.contains(relativePath) { draft.references.append(relativePath) }
            if folder { draft.folderReferences.insert(relativePath) }
            else { draft.folderReferences.remove(relativePath) }
        }
        navigator.showFolder(folder ? path : Array(path.dropLast()), on: cid)
        // This action targets the starter draft, never the reply box of a parked conversation.
        navigator.selectTab(.chats, on: cid, atRoot: true)
    }
}
