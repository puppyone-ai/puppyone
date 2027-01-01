import Foundation

extension AppStore {
    func reconcileFileAccess(_ next: [Computer], loadState: LoadState) {
        guard let files = backend.files, let account = files.fileAccount, signedIn else { return }
        var device: [String: FileGrant] = [:]
        var cloud: [String: FileGrant] = [:]
        for computer in next {
            if computer.isPersonalComputer, let registration = computer.registration {
                for (id, read) in computer.readAdmissions {
                    let volume = FileIdentity.volume(computer.id, registration: registration, folder: id)
                    device[volume] = FileGrant(read: read, write: computer.writeAdmissions[id])
                }
            } else if computer.isCloud, let key = computer.target?.admission {
                let volume = FileIdentity.volume(computer.id, registration: nil, folder: nil)
                cloud[volume] = FileGrant(read: key, write: key)
            }
        }
        fileRegistry.reconcile(account: account, personal: true, grants: device,
                               complete: directory.personalLoaded && directory.personalIssue?.retryable != true)
        fileRegistry.reconcile(account: account, personal: false, grants: cloud, complete: loadState == .ready)
    }

    private struct SelectedFile: Equatable {
        let id: FileIdentity
        let location: FileLocation
        var cid: String { location.target.id }
    }

    private func selectedFile(_ cid: String, path: [String]) throws -> SelectedFile {
        guard signedIn, !signingOut, let account = backend.files?.fileAccount,
              let computer = directory.computer(cid), let location = FileLocation(computer, path: path),
              !path.isEmpty, !computer.isPersonalComputer || (computer.registration != nil && path.count > 1)
        else { throw ServiceUnavailable() }
        let id = FileIdentity(account: account, computer: cid, registration: computer.registration, path: path)
        return SelectedFile(id: id, location: location)
    }

    private func current(_ file: SelectedFile, _ session: FileSession) -> Bool {
        !session.revoked && session.id == file.id && (try? selectedFile(file.cid, path: file.location.path)) == file
    }

    func cachedPreview(_ cid: String, path: [String]) -> FileSession? {
        guard let file = try? selectedFile(cid, path: path) else { return nil }
        return fileRegistry.cached(file.id)
    }

    func previewSession(_ cid: String, path: [String]) async throws -> FileSession {
        guard let files = backend.files else { throw ServiceUnavailable() }
        let file = try selectedFile(cid, path: path)
        let visit = workspace(cid).files.cache
        let result = try await visit.editorReads.read(path) { [self] in
            guard try selectedFile(cid, path: path) == file else { throw CancellationError() }
            let session = fileRegistry.session(file.id)
            do {
                try await preparePreview(file, session: session, files: files)
                try Task.checkCancellation()
                guard current(file, session) else { throw ServiceUnavailable() }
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
        guard workspaces[cid]?.files.cache === visit, current(file, result) else { throw CancellationError() }
        return result
    }

    private func preparePreview(_ file: SelectedFile, session: FileSession, files: any FileBrowser) async throws {
        session.autosave.reopen = { [weak self, weak session] in
            guard let self, let session, self.current(file, session) else { throw ServiceUnavailable() }
            let browser = self.workspace(file.cid).files
            switch browser.state ?? .closed {
            case .closed, .failed: browser.open(again: true)
            case .opening, .ready: break
            }
            guard browser.state == .ready else { throw ServiceUnavailable() }
            return try await self.fileWriter(file, for: session)
        }
        // A resumed text session reconciles via followFile's initial invalidation.
        if session.followsChanges { return }
        try await session.load {
            let preview = try await files.preview(file.location)
            guard current(file, session) else { throw ServiceUnavailable() }
            return preview
        }
    }

    func fileWriter(_ cid: String, path: [String], for session: FileSession) async throws -> FileWriter {
        try await fileWriter(selectedFile(cid, path: path), for: session)
    }

    private func fileWriter(_ file: SelectedFile, for session: FileSession) async throws -> FileWriter {
        guard let files = backend.files, current(file, session) else { throw ServiceUnavailable() }
        let writer = try await files.edit(file.location)
        guard current(file, session) else { throw ServiceUnavailable() }
        return FileWriter(base: writer.base, maxBytes: writer.maxBytes) { [weak self, weak session] base, next in
            guard let self, let session, self.current(file, session) else { throw ServiceUnavailable() }
            return try await writer.submit(base, next)
        }
    }

    /// The visible file owns one subscription. Returning to the foreground
    /// starts a new one with an initial invalidation covering missed changes.
    func followFile(_ cid: String, path: [String], session: FileSession) async {
        guard let files = backend.files, let file = try? selectedFile(cid, path: path) else { return }
        var delay = 1
        while !Task.isCancelled, session.followsChanges, current(file, session), workspace(cid).files.state == .ready {
            do {
                let watch = try await files.watchFile(file.location)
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
                            try await currentFile(file, session: session, files: files)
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

    private func currentFile(_ file: SelectedFile, session: FileSession, files: any FileBrowser) async throws -> FileUpdate {
        if session.editing {
            do {
                return .writable(try await fileWriter(file, for: session))
            } catch {
                // A replacement can cross an editing limit or become read-only.
                guard !Task.isCancelled, !session.revoked else { throw error }
            }
        }
        guard current(file, session) else { throw ServiceUnavailable() }
        let preview = try await files.preview(file.location)
        guard current(file, session), !session.editing || preview.readOnlyReason != nil else { throw ServiceUnavailable() }
        return .readOnly(preview)
    }
}
