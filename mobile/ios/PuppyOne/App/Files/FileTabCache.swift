import Foundation
import Observation

/// Bounded snapshots and pending reads for a single Files visit.
/// Replacing this object ends the visit, so a late read can only write to the old cache.
@MainActor @Observable
final class FileTabCache {
    let editorReads = FileReads<FileSession>()
    let folderReads = FileReads<[FileItem]>()
    let fileReads = FileReads<FileContent>()
    private var folders: [(Route, [FileItem])] = []
    private var preview: (Route, FileContent)?

    func rows(_ cid: String, _ path: [String]) -> [FileItem]? {
        folders.first { $0.0 == .folder(cid, path) }?.1
    }

    func remember(_ rows: [FileItem], on cid: String, path: [String]) {
        let key = Route.folder(cid, path)
        folders.removeAll { $0.0 == key }
        guard rows.count <= 2_000 else { return }
        if folders.count >= 3 { folders.removeFirst() }
        folders.append((key, rows))
    }

    func file(_ cid: String, _ path: [String]) -> FileContent? {
        preview?.0 == .file(cid, path) ? preview?.1 : nil
    }

    func remember(_ content: FileContent, on cid: String, path: [String]) {
        preview = content.fitsTabCache ? (.file(cid, path), content) : nil
    }
}

extension FileContent {
    var fitsTabCache: Bool {
        switch self {
        case .text(let text, _, _): text.utf8.count <= 2 * 1_024 * 1_024
        case .bytes(let bytes, _, _): bytes.count <= 4 * 1_024 * 1_024
        case .noPreview: false
        }
    }
}
