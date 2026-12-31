import Foundation
import Observation

extension Computer {
    /// The observation lifetime changes when a grant is reissued, even if
    /// the device, folder names and every displayed value still look alike.
    var historyLocations: [AgentLocation] {
        Set(folders).sorted().compactMap { AgentLocation(self, folder: $0) }
    }
}

/// One visible history reader per workspace, including during navigation
/// transitions. The Rust feed owns refresh timing and per-folder failures.
@MainActor @Observable
final class ServerHistory {
    private(set) var loading = true
    private(set) var failure: String?
    @ObservationIgnored private var feed: (any ServerHistoryFeedProtocol)?

    func stop() {
        feed?.stopHistory()
        feed = nil
        loading = false
        failure = nil
    }

    func follow(grants: [String: String],
                open: () throws -> any ServerHistoryFeedProtocol,
                current: () -> Bool,
                apply: (String, PersonalHistoryPage?) -> Void) async {
        guard !Task.isCancelled, current() else { return }
        stop()
        guard !grants.isEmpty else { return }
        loading = true
        let source: any ServerHistoryFeedProtocol
        do {
            source = try open()
        } catch {
            fail(error)
            return
        }
        feed = source
        defer {
            if feed === source {
                source.stopHistory()
                feed = nil
                loading = false
            }
        }
        do {
            try await withTaskCancellationHandler {
                while let update = try await source.nextHistory() {
                    guard !Task.isCancelled, feed === source, current(),
                          grants[update.folder] == update.admission else { return }
                    loading = update.loading
                    failure = update.issue
                    switch update.change {
                    case let .available(page): apply(update.folder, page)
                    case .denied: apply(update.folder, nil)
                    case .unavailable: break
                    }
                }
            } onCancel: { source.stopHistory() }
        } catch {
            if !Task.isCancelled, feed === source, current() { fail(error) }
        }
    }

    private func fail(_ error: Error) {
        loading = false
        failure = (error as? MobileError)?.text ?? "Couldn’t load chat groups."
    }
}

extension AppStore {
    func followChatHistory(on id: String, locations: [AgentLocation]) async {
        guard let service = backend as? any PersonalHistory, signedIn, !signingOut,
              let computer = directory.computer(id), computer.isPersonalComputer,
              computer.historyLocations == locations else { return }
        let history = workspace(id).chats.history
        let grants = Dictionary(uniqueKeysWithValues: locations.map { ($0.folder, $0.admission) })
        await history.follow(grants: grants) {
            try service.historyFeed(for: locations)
        } current: {
            self.signedIn && !self.signingOut &&
                self.workspaces[id]?.chats.history === history &&
                self.directory.computer(id)?.historyLocations == locations
        } apply: { folder, page in
            guard let computer = self.directory.computer(id) else { return }
            guard let page else {
                self.forgetDirectoryChats(on: id, folder: folder)
                return
            }
            self.applyDirectory(on: computer, rows: page.rows + page.historyOnly,
                                status: page.complete ? .complete : .partial, folder: folder,
                                projects: page.projects, primaryCount: page.rows.count)
        }
    }
}
