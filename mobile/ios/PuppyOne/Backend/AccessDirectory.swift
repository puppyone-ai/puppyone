import Foundation

@MainActor protocol AccessDirectory {
    func accessDevices() async throws -> [AccessInstallation]
}

extension CoreBackend: AccessDirectory {
    func accessDevices() async throws -> [AccessInstallation] {
        guard let core else { throw MobileError.Configuration }
        return try await core.accessDevices().map { device in
            let row = AccessRow(name: device.displayName(), platform: device.platform(),
                                suffix: String(device.registration().suffix(6)), isCurrent: device.isCurrent())
            return AccessInstallation(row: row) { try await device.revoke() }
        }
    }
}
