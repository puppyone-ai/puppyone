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

    func reconcileFileAccess(_ next: [Computer], loadState: LoadState) {
        guard let files = backend.files, let account = files.fileAccount, signedIn else { return }
        if directory.personalLoaded && directory.personalIssue?.retryable != true {
            let grants = files.fileGrants()
            fileRegistry.reconcile(account: account, personal: true, readable: grants.read, writable: grants.write)
        }
        if loadState == .ready {
            let volumes = Set(next.filter(\.isCloud).map { FileIdentity.volume($0.id, registration: nil, folder: nil) })
            fileRegistry.reconcile(account: account, personal: false, readable: volumes, writable: volumes)
        }
    }

    private func fileIdentity(_ cid: String, path: [String]) throws -> FileIdentity {
        guard signedIn, !signingOut, let account = backend.files?.fileAccount, let computer = directory.computer(cid),
              !path.isEmpty, !computer.isPersonalHost || (computer.registration != nil && path.count > 1)
        else { throw ServiceUnavailable() }
        return FileIdentity(account: account, computer: cid, registration: computer.registration, path: path)
    }

    func previewSession(_ cid: String, path: [String]) async throws -> FileSession {
        guard let files = backend.files else { throw ServiceUnavailable() }
        let key = try fileIdentity(cid, path: path)
        let session = fileRegistry.session(key)
        session.autosave.reopen = { [weak self, weak session] in
            guard let self, let session, !session.revoked, try self.fileIdentity(cid, path: path) == key
            else { throw ServiceUnavailable() }
            switch self.filesState[cid] ?? .closed {
            case .closed, .failed: self.openFiles(cid, again: true)
            case .opening, .ready: break
            }
            guard self.filesState[cid] == .ready else { throw ServiceUnavailable() }
            return try await self.fileWriter(cid, path: path, for: session)
        }
        try await session.load {
            let preview = try await files.preview(computerId: cid, path: path)
            guard try fileIdentity(cid, path: path) == key else { throw ServiceUnavailable() }
            return preview
        }
        return session
    }

    func fileWriter(_ cid: String, path: [String], for session: FileSession) async throws -> FileWriter {
        guard let files = backend.files, try fileIdentity(cid, path: path) == session.id else { throw ServiceUnavailable() }
        let writer = try await files.edit(computerId: cid, path: path)
        guard try fileIdentity(cid, path: path) == session.id else { throw ServiceUnavailable() }
        return FileWriter(base: writer.base) { [weak self, weak session] base, next in
            guard let self, let session, !session.revoked, try self.fileIdentity(cid, path: path) == session.id
            else { throw ServiceUnavailable() }
            return try await writer.submit(base, next)
        }
    }

    /// The visible file owns one subscription. Returning to the foreground
    /// starts a new one with an initial invalidation covering missed changes.
    func followFile(_ cid: String, path: [String], session: FileSession) async {
        guard let files = backend.files else { return }
        var delay = 1
        while !Task.isCancelled, session.followsChanges, filesState[cid] == .ready,
              (try? fileIdentity(cid, path: path)) == session.id {
            do {
                let watch = try await files.watchFile(computerId: cid, path: path)
                defer { watch.stop() }
                while !Task.isCancelled, session.followsChanges {
                    let changed = try await withTaskCancellationHandler {
                        try await watch.nextChange(visibleBytes: UInt64(session.source.utf8.count))
                    } onCancel: { watch.stop() }
                    guard changed else { return }
                    // Give atomic replacements time to settle. Keep the event
                    // pending while the keyboard or autosave owns the buffer.
                    try await Task.sleep(for: .milliseconds(120))
                    while session.followsChanges {
                        let applied = try await session.refresh {
                            try await currentFile(cid, path: path, session: session, files: files)
                        }
                        if applied { break }
                        try await Task.sleep(for: .milliseconds(250))
                    }
                    delay = 1
                }
            } catch {
                // Preserve the last good working copy through a transient
                // disconnect or a save that briefly removes the old path.
                do { try await Task.sleep(for: .seconds(delay)) } catch { return }
                delay = min(delay * 2, 30)
            }
        }
    }

    private func currentFile(_ cid: String, path: [String], session: FileSession,
                             files: any FileBrowser) async throws -> FileUpdate {
        if session.editing {
            do {
                return .writable(try await fileWriter(cid, path: path, for: session))
            } catch {
                // A replacement can cross an editing limit or become read-only.
                guard !Task.isCancelled, !session.revoked else { throw error }
            }
        }
        guard try fileIdentity(cid, path: path) == session.id else { throw ServiceUnavailable() }
        let preview = try await files.preview(computerId: cid, path: path)
        guard try fileIdentity(cid, path: path) == session.id,
              !session.editing || preview.readOnlyReason != nil else { throw ServiceUnavailable() }
        return .readOnly(preview)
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
