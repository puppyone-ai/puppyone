import Foundation

extension MobileFileWatch: FileWatch {}

extension CoreBackend {
    var fileAccount: String? { core?.fileAccountScope() }

    func client(for target: MachineTarget) throws -> Mobile {
        guard let core else { throw MobileError.Configuration }
        guard targets[target.id] == target else {
            throw MobileError.Failed(reason: String(localized: "Computer access changed."))
        }
        return core
    }

    func preview(_ file: FileLocation) async throws -> MobileFilePreview {
        let core = try client(for: file.target)
        if file.target.kind == .device {
            let folder = try personal.folder(for: file)
            return try await folder.filePreview(path: file.relativePath)
        }
        return try await core.filePreview(target: file.target, path: file.relativePath)
    }

    func watchFile(_ file: FileLocation) async throws -> any FileWatch {
        let core = try client(for: file.target)
        if file.target.kind == .device {
            let folder = try personal.folder(for: file)
            return try await folder.watchFile(path: file.relativePath)
        }
        return try await core.watchFile(target: file.target, path: file.relativePath)
    }

    func edit(_ file: FileLocation) async throws -> FileWriter {
        let core = try client(for: file.target)
        let opened: OpenFileEdit
        if file.target.kind == .device {
            let folder = try personal.folder(for: file, writing: true)
            opened = try await folder.editFile(path: file.relativePath)
        } else {
            opened = try await core.editFile(target: file.target, path: file.relativePath)
        }
        return FileWriter(base: opened.text, maxBytes: opened.maxBytes) { base, text in
            try await opened.handle.save(base: base, text: text)
        }
    }
}
