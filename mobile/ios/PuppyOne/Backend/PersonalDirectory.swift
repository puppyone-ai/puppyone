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

    func reset() {
        devices = []
    }

    func agentFolder(_ target: MachineTarget, _ folder: String?, admission: String) throws -> SharedFolder {
        guard let device = devices.first(where: { $0.target == target && $0.online && !$0.paused }),
              let grant = device.folders.first(where: { $0.id == folder && $0.agentAdmission == admission }) else {
            throw MobileError.Failed(reason: "This folder is no longer available. Choose a shared folder.")
        }
        return grant.handle
    }

    func folder(for file: FileLocation, writing: Bool = false) throws -> SharedFolder {
        guard let device = devices.first(where: { $0.target == file.target && $0.online }),
              let grant = device.folders.first(where: { $0.id == file.path.first }),
              grant.readAdmission == file.read,
              !writing || (file.write != nil && grant.writeAdmission == file.write) else {
            throw MobileError.Failed(reason: "This folder is no longer available. Choose a shared folder.")
        }
        return grant.handle
    }

    func list(_ file: FileLocation) async throws -> [FileEntry] {
        if !file.path.isEmpty {
            return try await folder(for: file).listFiles(path: file.relativePath)
        }
        guard let device = devices.first(where: { $0.target == file.target && $0.online }) else {
            throw MobileError.Failed(reason: "The computer is offline.")
        }
        return device.folders.map { grant in
            FileEntry(path: grant.id, name: grant.label, folder: true, kind: "folder", size: nil,
                      sizeText: "", modifiedMs: nil, modifiedText: "", empty: nil)
        }
    }
}

@MainActor
protocol PersonalHistory {
    func refreshPersonal()
    func personalHistory(at location: AgentLocation) async throws -> PersonalHistoryPage
}

extension CoreBackend: PersonalHistory, ServerAgentDirectory {
    private func agentFolder(at location: AgentLocation) throws -> SharedFolder {
        guard let target = location.target else { throw MobileError.Configuration }
        return try personal.agentFolder(target, location.folder, admission: location.admission)
    }

    func agentFeed(at location: AgentLocation, refresh: Bool) throws -> ServerAgentFeed {
        try agentFolder(at: location).agentFeed(refresh: refresh)
    }

    func personalHistory(at location: AgentLocation) async throws -> PersonalHistoryPage {
        let handle = try agentFolder(at: location)
        let rows = try await handle.sessions()
        _ = try agentFolder(at: location)
        return rows
    }
}
