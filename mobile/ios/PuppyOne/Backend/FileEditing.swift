import Foundation

extension MobileFileWatch: FileWatch {}

extension CoreBackend {
    var fileAccount: String? { core?.fileAccountScope() }

    func fileGrants() -> (read: Set<String>, write: Set<String>) {
        personal.fileGrants()
    }

    func preview(computerId: String, path: [String]) async throws -> MobileFilePreview {
        guard let core else { throw MobileError.Configuration }
        if try target(for: computerId).kind == .device {
            let folder = try personal.folder(computerId, path.first)
            return try await folder.filePreview(path: path.dropFirst().joined(separator: "/"))
        }
        return try await core.filePreview(computerId: computerId, path: path.joined(separator: "/"))
    }

    func watchFile(computerId: String, path: [String]) async throws -> any FileWatch {
        guard let core else { throw MobileError.Configuration }
        if try target(for: computerId).kind == .device {
            let folder = try personal.folder(computerId, path.first)
            return try await folder.watchFile(path: path.dropFirst().joined(separator: "/"))
        }
        return try await core.watchFile(computerId: computerId, path: path.joined(separator: "/"))
    }

    func edit(computerId: String, path: [String]) async throws -> FileWriter {
        guard let core else { throw MobileError.Configuration }
        let opened: OpenFileEdit
        if try target(for: computerId).kind == .device {
            let folder = try personal.folder(computerId, path.first)
            opened = try await folder.editFile(path: path.dropFirst().joined(separator: "/"))
        } else {
            opened = try await core.editFile(computerId: computerId, path: path.joined(separator: "/"))
        }
        return FileWriter(base: opened.text) { base, text in
            try await opened.handle.save(base: base, text: text)
        }
    }
}
