import Foundation
import Observation

/// Fresh identity per listing. A confirmation never refers to a recycled
/// row, even when the platform, label and visible suffix happen to match.
struct AccessRow: Identifiable, Equatable, Sendable {
    let id = UUID()
    let name: String
    let platform: String
    let suffix: String
    let isCurrent: Bool
}

struct AccessInstallation: Sendable {
    let row: AccessRow
    let remove: @MainActor @Sendable () async throws -> Void
}

/// The page owns reads. A confirmed revocation may already have reached the
/// service, so it stays single-flight across navigation and is never replayed.
@MainActor @Observable
final class DeviceAccess {
    private let read: @MainActor () async throws -> [AccessInstallation]
    private let page = PageRead<UUID, [AccessInstallation]>()
    private var visible = false
    private var removing = false

    init(read: @escaping @MainActor () async throws -> [AccessInstallation]) {
        self.read = read
    }

    var rows: [AccessRow] { page.value?.map(\.row) ?? [] }
    var busy: Bool { page.loading }
    var problem: String? { page.problem }

    @discardableResult
    func show() -> Task<Void, Never>? {
        visible = true
        return refresh()
    }

    @discardableResult
    func refresh() -> Task<Void, Never>? { run(nil) }

    @discardableResult
    func confirm(_ row: AccessRow) -> Task<Void, Never>? {
        guard let entry = page.value?.first(where: { $0.row.id == row.id }), !entry.row.isCurrent else { return nil }
        return run(entry)
    }

    private func run(_ entry: AccessInstallation?) -> Task<Void, Never>? {
        guard visible, !busy else { return nil }
        removing = entry != nil
        return page.load(UUID()) { [weak self, read] _ in
            if let entry {
                defer { if !Task.isCancelled { self?.removing = false } }
                try await entry.remove()
                try Task.checkCancellation()
            }
            guard self?.visible == true else { return [] }
            return try await read()
        }
    }

    func hide() {
        visible = false
        if !removing { page.clear() }
    }

    func reset() {
        visible = false
        removing = false
        page.clear()
    }
}
