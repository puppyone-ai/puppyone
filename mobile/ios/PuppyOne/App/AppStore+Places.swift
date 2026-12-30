import Foundation

@MainActor protocol ServerAgentDirectory {
    func agentFeed(_ cid: String, folder: String, refresh: Bool) throws -> ServerAgentFeed
}

@MainActor protocol MachineDirectorySink: AnyObject {
    func didReadMachines(loaded: Bool, issue: PersonalIssue?)
    func didChangeSessionLoading(_ id: String, loading: Bool)
}

extension AppStore: MachineDirectorySink {
    func didChangeSessionLoading(_ id: String, loading: Bool) {
        directory.setLoadingSessions(loading, on: id)
    }

    func didReadMachines(loaded: Bool, issue: PersonalIssue?) {
        directory.personalLoaded = loaded
        directory.personalIssue = issue
    }
}

/// Where the person is: the computer they were in last time, and what waits for them on the others.
extension AppStore {
    func agentFeed(at place: Place, refresh: Bool) throws -> ServerAgentFeed {
        guard let source = backend as? any ServerAgentDirectory, let folder = place.folder,
              directory.computer(place.cid)?.canSend(in: folder) == true else { throw ServiceUnavailable() }
        return try source.agentFeed(place.cid, folder: folder, refresh: refresh)
    }

    var hasAccessDevices: Bool { backend is any AccessDirectory }

    func accessDevices() async throws -> [AccessDevice] {
        guard let service = backend as? any AccessDirectory else { throw ServiceUnavailable() }
        return try await service.accessDevices()
    }

    /// Cloud projects and personal ServerConnections may arrive in either order. Never replace populated tiles.
    var loadingFirstComputers: Bool {
        guard directory.computers.isEmpty, account?.state != .offline else { return false }
        if loadState == .idle || loadState == .loading { return true }
        return backend is any PersonalHistory && !directory.personalLoaded
    }

    /// The app opens where the person left off: inside the computer they were in (Home one Back away), or Home.
    /// Once per launch, the first time the computers are ready, and only if nothing has navigated yet. It lands
    /// on the computer's chats: opening the app never opens a Files or Screen that would wake it.
    func restorePlace() {
        guard !navigator.restoredPlace, signedIn, loadState == .ready else { return }
        if let id = preferences.lastComputer, directory.computer(id) == nil,
           syncsRemoteHistory, backend is any PersonalHistory, !directory.personalLoaded { return }
        navigator.restoredPlace = true
        guard navigator.path.isEmpty, let cid = preferences.lastComputer else { return }
        if directory.computer(cid) != nil {
            navigator.openComputer(cid)
        } else if directory.personalIssue == nil {
            preferences.lastComputer = nil
        }
    }

    /// Kept as the person moves, so the next launch can come back here.
    func rememberPlace() {
        guard signedIn else { return }
        preferences.lastComputer = navigator.currentComputer
    }

    /// Every chat waiting for the person, newest first (Home lists them on top).
    var asks: [ChatModel] {
        directory.allChats.filter { $0.st == .approval }
    }

    /// How many chats wait for the person on computers other than `cid` (beside Back on a computer's page).
    func asks(otherThan cid: String) -> Int {
        directory.allChats.reduce(0) { $0 + ($1.st == .approval && $1.c != cid ? 1 : 0) }
    }
}
