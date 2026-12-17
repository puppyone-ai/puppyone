import Foundation

/// These are the owner's grants, not cloud project IDs. Never infer a grant from a display path.
@MainActor
final class PersonalDirectory {
    private var devices: [PersonalComputerInfo] = []
    private var generation = 0
    private var loading = false
    private var again = false
    private var account: String?

    var computers: [Computer] {
        devices.map { device in
            var computer = Computer(id: device.id, name: device.name, shape: "macbook", color: "#667780",
                                    kind: "local", status: device.online ? .online : .offline,
                                    folders: device.folders.filter(\.agent).map(\.id))
            computer.folderLabels = Dictionary(uniqueKeysWithValues: device.folders.map { ($0.id, $0.label) })
            return computer
        }
    }

    func reset() {
        generation += 1
        devices = []
        account = nil
        loading = false
        again = false
    }

    func refresh(_ core: Mobile, publish: @escaping @MainActor () -> Void) {
        guard core.account().state == .signedIn else { return }
        if account != core.account().email { reset() }
        account = core.account().email
        if loading {
            again = true
            return
        }
        loading = true
        let token = generation
        Task {
            repeat {
                again = false
                let result = try? await core.personalComputers()
                guard token == generation else { return }
                if let result, core.account().state == .signedIn, core.account().email == account {
                    devices = result
                    publish()
                }
            } while again
            loading = false
        }
    }

    func folder(_ cid: String, _ id: String?, agent: Bool = false) throws -> SharedFolder {
        guard let device = devices.first(where: { $0.id == cid && $0.online }),
              let grant = device.folders.first(where: { $0.id == id }), !agent || grant.agent else {
            throw MobileError.Failed(reason: "This folder is no longer available. Choose a shared folder.")
        }
        return grant.handle
    }

    func list(_ cid: String, path: String) async throws -> [FileEntry] {
        let parts = path.split(separator: "/").map(String.init)
        if let first = parts.first {
            return try await folder(cid, first).listFiles(path: parts.dropFirst().joined(separator: "/"))
        }
        guard let device = devices.first(where: { $0.id == cid && $0.online }) else {
            throw MobileError.Failed(reason: "The computer is offline.")
        }
        return device.folders.map { grant in
            FileEntry(path: grant.id, name: grant.label, folder: true, kind: "folder", size: nil,
                      sizeText: "", modifiedMs: nil, modifiedText: "", empty: nil)
        }
    }

    func read(_ cid: String, path: String) async throws -> FileContent {
        let parts = path.split(separator: "/").map(String.init)
        return try await folder(cid, parts.first).readFile(path: parts.dropFirst().joined(separator: "/"))
    }
}

@MainActor
protocol PersonalHistory {
    func refreshPersonal()
    func personalHistory(computer: String, folder: String) async throws -> [SessionInfo]
}

extension CoreBackend: PersonalHistory {
    func personalHistory(computer: String, folder: String) async throws -> [SessionInfo] {
        let handle = try personal.folder(computer, folder, agent: true)
        let rows = try await handle.sessions()
        _ = try personal.folder(computer, folder, agent: true)
        return rows
    }
}
