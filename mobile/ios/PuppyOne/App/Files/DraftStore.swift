import Foundation
import CryptoKit

struct FileIdentity: Hashable, Codable {
    let account: String
    let volume: String
    let resource: String

    static func digest(_ text: String) -> String {
        SHA256.hash(data: Data(text.utf8)).map { String(format: "%02x", $0) }.joined()
    }

    static func volume(_ computer: String, registration: String?, folder: String?) -> String {
        let key = [computer, registration ?? "", folder ?? ""].joined(separator: "\0")
        return (registration == nil ? "cloud-" : "device-") + digest(key)
    }

    init(account: String, computer: String, registration: String?, path: [String]) {
        self.account = Self.digest(account)
        volume = Self.volume(computer, registration: registration, folder: registration == nil ? nil : path.first)
        resource = Self.digest(volume + "\0" + path.joined(separator: "/"))
    }
}

struct FileDraft: Codable {
    let version: Int
    let identity: FileIdentity
    let base: String
    let pending: String?
    let source: String
    let format: String
    let serial: Int
    let date: Date
    let cursor: Int
    // Earlier manual-save drafts require explicit recovery before they can sync.
    var autosave: Bool? = nil
}

/// Small, bounded snapshots. Serialized on the same actor as discard, sign-out and
/// acknowledgement so a delayed write cannot recreate a purged draft.
@MainActor
struct DraftStore {
    let root: URL

    init(root: URL = URL.applicationSupportDirectory.appending(path: "FileDrafts/v1")) {
        self.root = root
    }

    private func url(_ key: FileIdentity) -> URL {
        root.appending(path: key.account).appending(path: key.volume + "-" + key.resource + ".draft")
    }

    func read(_ key: FileIdentity) throws -> FileDraft? {
        let path = url(key)
        guard FileManager.default.fileExists(atPath: path.path) else { return nil }
        let draft = try JSONDecoder().decode(FileDraft.self, from: Data(contentsOf: path))
        guard draft.version == 1, draft.identity == key else { throw CocoaError(.fileReadCorruptFile) }
        return draft
    }

    func write(_ draft: FileDraft) throws {
        let path = url(draft.identity)
        var directory = path.deletingLastPathComponent()
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        var flags = URLResourceValues()
        flags.isExcludedFromBackup = true
        try directory.setResourceValues(flags)
        #if os(iOS)
        let options: Data.WritingOptions = [.atomic, .completeFileProtection]
        #else
        let options: Data.WritingOptions = [.atomic]
        #endif
        try JSONEncoder().encode(draft).write(to: path, options: options)
    }

    func remove(_ key: FileIdentity) throws {
        let path = url(key)
        if FileManager.default.fileExists(atPath: path.path) { try FileManager.default.removeItem(at: path) }
    }

    func prune(account: String, personal: Bool, keeping volumes: Set<String>) {
        prune(account: account) { $0.hasPrefix(personal ? "device-" : "cloud-") && !volumes.contains($0) }
    }

    func remove(account: String, volumes: Set<String>) {
        prune(account: account) { volumes.contains($0) }
    }

    private func prune(account: String, removing: (String) -> Bool) {
        let folder = root.appending(path: FileIdentity.digest(account))
        let files = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
        for file in files where file.pathExtension == "draft" {
            let name = file.deletingPathExtension().lastPathComponent
            let volume = String(name.dropLast(65))
            if removing(volume) { try? FileManager.default.removeItem(at: file) }
        }
    }

    func clear() {
        try? FileManager.default.removeItem(at: root)
    }
}
