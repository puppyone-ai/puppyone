import Foundation

/// Files, versions, the terminal and the user's own CLIs, for views. Remote reads throw
/// `ServiceUnavailable` when the backend has no such service; their screens are only reachable
/// when the matching `capabilities` flag is on.
extension AppStore {
    struct ServiceUnavailable: LocalizedError {
        var errorDescription: String? { String(localized: "Not available on this computer.") }
    }

    // MARK: Computer files

    func folderItems(_ cid: String, _ path: [String]) async throws -> [FileItem] {
        if capabilities.remoteFiles {
            let personalRoot = path.isEmpty && directory.computer(cid)?.isPersonalHost == true
            return try await listFiles(cid, path: path.joined(separator: "/")).map { entry in
                var item = FileItem(core: entry)
                if personalRoot { item.grant = entry.path }
                return item
            }
        }
        #if DEBUG
        if !path.isEmpty, ProcessInfo.processInfo.environment["PUPPYONE_SAMPLE_SLOW_FOLDER"] == "1" {
            try await Task.sleep(for: .seconds(5))
        }
        #endif
        let nodes = path.isEmpty ? rootFolders(cid) : (fileNode(cid, path: path)?.kids ?? [])
        return nodes.map(FileItem.init(sample:))
    }

    func filesReady(_ cid: String) -> Bool {
        !capabilities.remoteFiles || filesState[cid] == .ready
    }

    func listFiles(_ cid: String, path: String) async throws -> [FileEntry] {
        guard let files = backend.files else { throw ServiceUnavailable() }
        return try await files.listFiles(computerId: cid, path: path)
    }

    func readFile(_ cid: String, path: String) async throws -> FileContent {
        guard let files = backend.files else { throw ServiceUnavailable() }
        return try await files.readFile(computerId: cid, path: path)
    }

    func versions(_ cid: String, more: Bool) async throws -> VersionList {
        guard let files = backend.files else { throw ServiceUnavailable() }
        return try await files.versions(computerId: cid, more: more)
    }

    func version(_ cid: String, id: String) async throws -> VersionInfo {
        guard let files = backend.files else { throw ServiceUnavailable() }
        return try await files.version(computerId: cid, versionId: id)
    }

    // MARK: Offline files and history (`capabilities.localFiles`)

    func rootFolders(_ cid: String) -> [FileNode] {
        backend.localContent?.rootFolders(computerId: cid) ?? []
    }

    func fileNode(_ cid: String, path: [String]) -> FileNode? {
        backend.localContent?.fileNode(computerId: cid, path: path)
    }

    func fileBody(_ cid: String, path: [String]) -> FileBody? {
        backend.localContent?.fileBody(computerId: cid, path: path)
    }

    func commits(_ cid: String) -> [Commit] {
        backend.localContent?.commits(computerId: cid) ?? []
    }

    func changes(_ cid: String) -> [FileChange] {
        backend.localContent?.changes(computerId: cid) ?? []
    }

    func diff(path: String, add: Int, del: Int) -> [DiffLine] {
        backend.localContent?.diff(path: path, add: add, del: del) ?? []
    }

    func restoreCommit(_ cid: String, commitId: String) {
        backend.localContent?.restoreCommit(computerId: cid, commitId: commitId)
    }

    // MARK: Terminal (`capabilities.terminal`)

    func terminalLog(_ cid: String) -> [String] {
        backend.terminal?.terminalLog(computerId: cid) ?? []
    }

    func runTerminal(_ cid: String, folder: String?, line: String) {
        backend.terminal?.runTerminal(computerId: cid, folder: folder, line: line)
    }

    // MARK: The user's own CLIs (`capabilities.personalAgents`)

    func probeAgents(_ cid: String) {
        backend.agents?.probeAgents(computerId: cid)
    }

    func selectPersonalAgent(_ cid: String, cliId: String?, model: String?, effort: String?) {
        backend.agents?.selectPersonalAgent(computerId: cid, cliId: cliId, model: model, effort: effort)
    }

    func requestCliSignIn(_ cid: String, cliId: String) {
        backend.agents?.requestCliSignIn(computerId: cid, cliId: cliId)
    }

    func reopenCliSignIn(_ cid: String) {
        backend.agents?.reopenCliSignIn(computerId: cid)
    }

    func retryCli(_ cid: String, cliId: String) {
        backend.agents?.retryCli(computerId: cid, cliId: cliId)
    }

    func cancelCliSignIn(_ cid: String) {
        backend.agents?.cancelCliSignIn(computerId: cid)
    }


}
