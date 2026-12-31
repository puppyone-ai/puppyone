import Foundation
import Observation

/// The three features share a computer's lifetime. Constructing a workspace never wakes a machine.
@MainActor @Observable
final class ComputerWorkspace {
    let chats: WorkspaceChats
    let files: WorkspaceFiles
    private(set) var screen: ScreenFeed?
    @ObservationIgnored private var visiting = false
    @ObservationIgnored private var folder: [String]?

    init(chats: WorkspaceChats, files: WorkspaceFiles) {
        self.chats = chats
        self.files = files
    }

    func ensureScreen() -> ScreenFeed {
        if let screen { return screen }
        let feed = ScreenFeed(cid: chats.cid)
        screen = feed
        return feed
    }

    func closeScreen() {
        screen?.revoke()
        screen = nil
    }

    func navigate(routes: Set<Route>, chatIDs: Set<String>, folder: [String]?, screenVisible: Bool) {
        if !screenVisible { screen?.releaseInput() }
        if self.folder != folder {
            self.folder = folder
            files.query = ""
        }
        chats.retain(chatIDs)
        files.retain(routes)
        let here = !chatIDs.isEmpty || routes.contains { $0.computerId == chats.cid }
        if visiting && !here {
            chats.draft.picker.stop()
            files.endVisit()
        }
        visiting = here
    }

    func revoke(on computer: Computer, paths: Set<String>, agents: Set<String>) {
        if !paths.isEmpty {
            files.query = ""
            files.endVisit()
        }
        let draft = chats.draft
        let current = computer.validFolder(draft.folder)
        draft.revoke(agents.union(paths), current: current)
        // Keep an invalid selection until the user explicitly chooses another grant.
        if let current, agents.contains(current) { draft.folder = current }
    }

    func stopReaders() {
        chats.stopReaders()
        files.endVisit()
        closeScreen()
    }
}

extension AppStore {
    /// React to the final stack (including parked routes), independent of SwiftUI appearance order.
    func navigationChanged() {
        guard signedIn, !signingOut else { return }
        let routes = navigator.retainedRoutes
        if !routes.contains(where: { if case .file = $0 { return true } else { return false } }) {
            fileRegistry.releasePreview()
        }
        var active: [String: Set<String>] = [:]
        for route in routes {
            if case .chat(let id) = route, let chat = directory.chat(id) {
                active[chat.c, default: []].insert(id)
            }
        }
        if let cid = navigator.currentComputer { _ = workspace(cid) }
        if case .chat(let id) = navigator.path.last { chats(for: id)?.openChat(id) }
        for (cid, space) in workspaces {
            let visible = navigator.path.last == .computer(cid) && navigator.computerTab[cid] == .screen
            space.navigate(routes: routes, chatIDs: active[cid] ?? [], folder: navigator.filesPath[cid], screenVisible: visible)
        }
    }

    func releaseInput() {
        for space in workspaces.values { space.screen?.releaseInput() }
    }

    /// Pull-to-refresh is local to the visible tab. Account and machine refreshes stay on Home.
    func refresh(_ tab: ComputerTab, on cid: String) {
        guard !Task.isCancelled, signedIn, !signingOut,
              navigator.path.last == .computer(cid), (navigator.computerTab[cid] ?? .chats) == tab,
              let computer = directory.computer(cid) else { return }
        let space = workspace(cid)
        switch tab {
        case .chats:
            space.chats.refreshList()
            let draft = space.chats.draft
            if computer.isPersonalComputer, let folder = computer.validFolder(draft.folder) {
                followAgents(draft.picker, at: Place(cid: cid, folder: folder), refresh: true)
            }
        case .files: space.files.refresh()
        case .screen: space.screen?.refresh()
        }
    }
}
