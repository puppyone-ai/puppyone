import Foundation

extension AppStore {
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
              !path.isEmpty, !computer.isPersonalComputer || (computer.registration != nil && path.count > 1)
        else { throw ServiceUnavailable() }
        return FileIdentity(account: account, computer: cid, registration: computer.registration, path: path)
    }

    func cachedPreview(_ cid: String, path: [String]) -> FileSession? {
        guard let key = try? fileIdentity(cid, path: path) else { return nil }
        return fileRegistry.cached(key)
    }

    func previewSession(_ cid: String, path: [String]) async throws -> FileSession {
        guard let files = backend.files else { throw ServiceUnavailable() }
        let key = try fileIdentity(cid, path: path)
        let visit = workspace(cid).files.cache
        let result = try await visit.editorReads.read(path) { [self] in
            let session = fileRegistry.session(key)
            do {
                try await preparePreview(cid, path: path, key: key, session: session, files: files)
                try Task.checkCancellation()
                guard try fileIdentity(cid, path: path) == key, !session.revoked else { throw ServiceUnavailable() }
            } catch {
                if session.content == nil { fileRegistry.leave(session) }
                throw error
            }
            return session
        }
        let route = Route.file(cid, path)
        if Task.isCancelled, navigator.path.last != route {
            fileRegistry.leave(result, switchingTabs: navigator.retainedRoutes.contains(route))
        }
        try Task.checkCancellation()
        guard workspaces[cid]?.files.cache === visit, result.id == key else { throw CancellationError() }
        return result
    }

    private func preparePreview(_ cid: String, path: [String], key: FileIdentity,
                                session: FileSession, files: any FileBrowser) async throws {
        session.autosave.reopen = { [weak self, weak session] in
            guard let self, let session, !session.revoked, try self.fileIdentity(cid, path: path) == key
            else { throw ServiceUnavailable() }
            switch self.workspace(cid).files.state ?? .closed {
            case .closed, .failed: self.workspace(cid).files.open(again: true)
            case .opening, .ready: break
            }
            guard self.workspace(cid).files.state == .ready else { throw ServiceUnavailable() }
            return try await self.fileWriter(cid, path: path, for: session)
        }
        // A resumed text session reconciles via followFile's initial invalidation.
        if session.followsChanges { return }
        try await session.load {
            let preview = try await files.preview(computerId: cid, path: path)
            guard try fileIdentity(cid, path: path) == key else { throw ServiceUnavailable() }
            return preview
        }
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
        while !Task.isCancelled, session.followsChanges, workspace(cid).files.state == .ready,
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
}
