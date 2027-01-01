import Foundation
import Observation

/// One read per path. A view disappearing only cancels that waiter. A new visit gets
/// a fresh cache, so even a bridge which ignores cancellation cannot restore revoked data.
@MainActor
final class FileReads<Value: Sendable> {
    private var running: [[String]: Task<Value, Error>] = [:]

    func read(_ path: [String], using fetch: @escaping @MainActor () async throws -> Value) async throws -> Value {
        try Task.checkCancellation()
        if let pending = running[path] { return try await pending.value }
        let task = Task {
            defer { running[path] = nil }
            try Task.checkCancellation()
            let result = try await fetch()
            try Task.checkCancellation()
            return result
        }
        running[path] = task
        return try await task.value
    }

    func cancel() {
        for task in running.values { task.cancel() }
    }
}

@MainActor @Observable
final class WorkspaceFiles {
    let cid: String
    private let backend: any Backend
    private let directory: ChatDirectory
    var query = ""
    var state: FilesState?
    private(set) var refreshID = 0
    private(set) var cache = FileTabCache()
    @ObservationIgnored var readingOffsets: [Route: CGPoint] = [:]

    init(cid: String, backend: any Backend, directory: ChatDirectory) {
        self.cid = cid
        self.backend = backend
        self.directory = directory
    }

    var ready: Bool { backend.files == nil || state == .ready }

    func open(again: Bool = false) {
        guard let files = backend.files, let target = directory.computer(cid)?.target else { return }
        state = files.openFiles(target: target, again: again)
    }

    func refresh() {
        refreshID &+= 1
        if case .failed = state { open(again: true) }
    }

    func retain(_ routes: Set<Route>) {
        readingOffsets = readingOffsets.filter { routes.contains($0.key) }
    }

    func endVisit() {
        readingOffsets.removeAll()
        cache.editorReads.cancel()
        cache.folderReads.cancel()
        cache.fileReads.cancel()
        cache = FileTabCache()
    }

    func rows(_ path: [String]) async throws -> [FileItem] {
        let visit = cache
        let selection = FileLocation(directory.computer(cid), path: path)
        let rows = try await visit.folderReads.read(path) { [self] in
            if let files = backend.files {
                guard let selection else { throw AppStore.ServiceUnavailable() }
                let root = path.isEmpty && selection.target.kind == .device
                return try await files.listFiles(selection).map { entry in
                    var item = FileItem(core: entry)
                    if root { item.grant = entry.path }
                    return item
                }
            }
            #if DEBUG
            if !path.isEmpty, ProcessInfo.processInfo.environment["PUPPYONE_SAMPLE_SLOW_FOLDER"] == "1" {
                try await Task.sleep(for: .seconds(5))
            }
            #endif
            let local = backend.localContent
            let nodes = path.isEmpty ? local?.rootFolders(computerId: cid) : local?.fileNode(computerId: cid, path: path)?.kids
            return (nodes ?? []).map(FileItem.init(sample:))
        }
        guard cache === visit else { throw CancellationError() }
        visit.remember(rows, on: cid, path: path)
        try Task.checkCancellation()
        return rows
    }

    func preview(_ path: [String]) async throws -> FileContent {
        guard let files = backend.files, let selection = FileLocation(directory.computer(cid), path: path)
        else { throw AppStore.ServiceUnavailable() }
        let visit = cache
        let content = try await visit.fileReads.read(path) {
            try await files.readFile(selection)
        }
        guard cache === visit else { throw CancellationError() }
        visit.remember(content, on: cid, path: path)
        try Task.checkCancellation()
        return content
    }
}
