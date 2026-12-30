import Foundation

/// These are the owner's grants, not cloud project IDs. Never infer a grant from a display path.
@MainActor
final class PersonalDirectory {
    private var devices: [PersonalComputerInfo] = []
    func apply(_ snapshot: MachineSnapshot) {
        devices = snapshot.personal
    }

    var computers: [Computer] {
        devices.map { device in
            let shape = ["windows", "win32"].contains(device.platform) ? "thinkpad" : "macbook"
            var computer = Computer(id: device.target.id, name: device.name, shape: shape, color: "#667780",
                                    kind: "device", status: device.online ? .online : .offline,
                                    hw: device.platform, seen: device.lastSeenAt.flatMap(Chat.parseDate).map(Chat.compactTime),
                                    folders: device.folders.filter { $0.agentAdmission != nil }.map(\.id))
            computer.target = device.target
            for folder in device.folders {
                computer.readAdmissions[folder.id] = folder.readAdmission
                computer.writeAdmissions[folder.id] = folder.writeAdmission
                computer.agentAdmissions[folder.id] = folder.agentAdmission
            }
            computer.paused = device.paused
            computer.registration = device.registration
            computer.entryFolder = device.entryFolder
            computer.folderLabels = Dictionary(uniqueKeysWithValues: device.folders.map { ($0.id, $0.label) })
            return computer
        }
    }

    func fileGrants() -> (read: Set<String>, write: Set<String>) {
        var read = Set<String>()
        var write = Set<String>()
        for device in devices {
            for folder in device.folders {
                let key = FileIdentity.volume(device.target.id, registration: device.registration, folder: folder.id)
                read.insert(key)
                if folder.writeAdmission != nil { write.insert(key) }
            }
        }
        return (read, write)
    }

    func reset() {
        devices = []
    }

    func folder(_ cid: String, _ id: String?, agent: Bool = false, admission: String? = nil) throws -> SharedFolder {
        guard let device = devices.first(where: { $0.target.id == cid && $0.online }),
              let grant = device.folders.first(where: { $0.id == id }), !agent || grant.agentAdmission != nil,
              admission == nil || (agent ? grant.agentAdmission : grant.readAdmission) == admission else {
            throw MobileError.Failed(reason: "This folder is no longer available. Choose a shared folder.")
        }
        return grant.handle
    }

    func list(_ cid: String, path: String) async throws -> [FileEntry] {
        let parts = path.split(separator: "/").map(String.init)
        if let first = parts.first {
            return try await folder(cid, first).listFiles(path: parts.dropFirst().joined(separator: "/"))
        }
        guard let device = devices.first(where: { $0.target.id == cid && $0.online }) else {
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
    func personalHistory(computer: String, folder: String) async throws -> PersonalHistoryPage
}

@MainActor protocol AccessDirectory {
    func accessDevices() async throws -> [AccessDevice]
}

extension CoreBackend: AccessDirectory {
    func accessDevices() async throws -> [AccessDevice] {
        guard let core else { throw MobileError.Configuration }
        return try await core.accessDevices()
    }
}

extension CoreBackend: PersonalHistory, ServerAgentDirectory {
    func agentFeed(_ cid: String, folder: String, refresh: Bool) throws -> ServerAgentFeed {
        try personal.folder(cid, folder, agent: true).agentFeed(refresh: refresh)
    }

    func personalHistory(computer: String, folder: String) async throws -> PersonalHistoryPage {
        let handle = try personal.folder(computer, folder, agent: true)
        let rows = try await handle.sessions()
        _ = try personal.folder(computer, folder, agent: true)
        return rows
    }
}
