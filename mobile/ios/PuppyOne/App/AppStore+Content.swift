import Foundation

/// Files, versions, the terminal and the user's own CLIs, for views. Remote reads throw
/// `ServiceUnavailable` when the backend has no such service; their screens are only reachable
/// when the matching `capabilities` flag is on.
extension AppStore {
    struct ServiceUnavailable: LocalizedError {
        var errorDescription: String? { String(localized: "Not available on this computer.") }
    }

    // MARK: Computer files

    func filesReady(_ cid: String) -> Bool { workspace(cid).files.ready }

    struct VersionKey: Equatable {
        let target: MachineTarget
        let id: String
    }

    private func history(on target: MachineTarget) throws -> any FileBrowser {
        guard signedIn, !signingOut, target.kind == .cloud, directory.computer(target.id)?.target == target,
              let files = backend.files else { throw ServiceUnavailable() }
        return files
    }

    func loadVersions(_ page: PageRead<MachineTarget, VersionList>, on computer: Computer, more: Bool = false) {
        page.load(computer.target, more: more) { [weak self] target in
            guard let self else { throw CancellationError() }
            let result = try await history(on: target).versions(target: target, more: more)
            _ = try history(on: target)
            return result
        }
    }

    func loadVersion(_ page: PageRead<VersionKey, VersionInfo>, for key: VersionKey?) {
        page.load(key) { [weak self] selection in
            guard let self else { throw CancellationError() }
            let result = try await history(on: selection.target).version(target: selection.target, versionId: selection.id)
            _ = try history(on: selection.target)
            return result
        }
    }

    // MARK: Offline files and history (`capabilities.localFiles`)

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

    // MARK: The user's own CLIs (`capabilities.cloudAgents`)

    func probeAgents(_ cid: String) {
        guard signedIn, !signingOut, let target = directory.computer(cid)?.target else { return }
        backend.agents?.probeAgents(target: target)
    }

    func selectCloudAgent(_ target: MachineTarget, cliId: String?, model: String?, effort: String?) -> Bool {
        guard signedIn, !signingOut, let agents = backend.agents, target.kind == .cloud,
              directory.computer(target.id)?.target == target else { return false }
        return agents.selectCloudAgent(target: target, cliId: cliId, model: model, effort: effort)
    }

    func retryCli(_ target: MachineTarget, cliId: String) {
        guard signedIn, !signingOut, directory.computer(target.id)?.target == target else { return }
        backend.agents?.retryCli(target: target, cliId: cliId)
    }
}
