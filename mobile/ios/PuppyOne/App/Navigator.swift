import Foundation
import Observation

/// Observable navigation stack and transient UI chrome state (sheets, a computer's tab and folder, screen island).
@MainActor @Observable
final class Navigator {
    var path: [Route] = [] {
        didSet {
            if path != oldValue {
                navigationRevision &+= 1
                if let previous = Self.computer(in: oldValue), previous != currentComputer {
                    suspended.removeAll()
                }
                // An explicit push (including a link from another tab) supersedes the parked page.
                if let tab = path.last?.detailTab { suspended[tab] = nil }
                didNavigate?()
            }
        }
    }
    private(set) var navigationRevision: UInt64 = 0
    private(set) var tabRevision: UInt64 = 0
    /// Visible routes plus each inactive tab's saved suffix, scoped to this visit.
    @ObservationIgnored private var suspended: [ComputerTab: [Route]] = [:]
    @ObservationIgnored var didNavigate: (() -> Void)?
    var retainedRoutes: Set<Route> { Set(path + suspended.values.flatMap { $0 }) }

    private var creation: String?

    func beginCreation(_ operation: String) -> UInt64 {
        creation = operation
        return navigationRevision
    }

    func ownsCreation(_ operation: String, revision: UInt64) -> Bool {
        creation == operation && navigationRevision == revision
    }

    func finishCreation(_ id: String, operation: String, revision: UInt64) {
        guard ownsCreation(operation, revision: revision), path.last == .newComputer else { return }
        creation = nil
        path.removeLast()
        if path.last == .computers { path.removeLast() }
        if case .computer(let current) = path.last { switchComputer(from: current, to: id) }
        else { openComputer(id) }
    }
    var showNewChat = false
    var newChatPlace: Place?
    var newChatText = ""
    /// The tab each computer's page shows. A computer opened without one shows its chats.
    var computerTab: [String: ComputerTab] = [:]
    /// The folder each computer's Files tab is in, so it is still there after a chat or another tab.
    var filesPath: [String: [String]] = [:] {
        didSet { if oldValue != filesPath { didNavigate?() } }
    }
    var islandExpanded = false
    /// Whether this launch already went back to where the person left off (`AppStore.restorePlace`).
    @ObservationIgnored var restoredPlace = false

    func startNewChat(_ cid: String, folder: String?, text: String = "") {
        newChatPlace = Place(cid: cid, folder: folder)
        newChatText = text
        showNewChat = true
    }

    func clearNewChatDraft() {
        newChatPlace = nil
        newChatText = ""
    }

    /// A computer's page on `tab`. When that page is already in the stack (below a chat or a file), back to it;
    /// otherwise on top.
    func openComputer(_ cid: String, tab: ComputerTab = .chats) {
        computerTab[cid] = tab
        if let i = path.lastIndex(of: .computer(cid)) {
            if i + 1 == path.count { didNavigate?() }
            else { path.removeSubrange((i + 1)...) }
        } else {
            path.append(.computer(cid))
        }
    }

    /// Another computer in place of this one (the switcher above a computer's page): same depth, on its chats,
    /// so moving between computers never lands on a Files or Screen that would wake them.
    func switchComputer(from cid: String, to next: String) {
        guard next != cid else { return }
        computerTab[next] = .chats
        if let i = path.lastIndex(of: .computer(cid)) {
            path.removeSubrange((i + 1)...)
            path[i] = .computer(next)
        } else {
            path.append(.computer(next))
        }
    }

    func selectTab(_ tab: ComputerTab, on cid: String, atRoot: Bool = false,
                   chatAvailable: (String) -> Bool = { _ in true }) {
        islandExpanded = false
        var base = path
        if let index = path.lastIndex(of: .computer(cid)) {
            base.removeSubrange((index + 1)...)
        } else {
            // Search and notifications can open a detail without its parent computer.
            while let route = base.last, route.detailTab == .chats || route.computerId == cid {
                base.removeLast()
            }
        }
        // A link can cross tabs (chat → diff, history → chat). Keep each Back stack independent.
        let details = path.dropFirst(base.count)
        for owner in [ComputerTab.chats, .files] {
            let stack = details.filter { $0.detailTab == owner }
            if !stack.isEmpty { suspended[owner] = stack }
        }
        if base.last != .computer(cid) { base.append(.computer(cid)) }
        let saved = suspended.removeValue(forKey: tab) ?? []
        if !atRoot {
            base.append(contentsOf: saved.filter { route in
                if case .chat(let id) = route { return chatAvailable(id) }
                return route.computerId == cid
            })
        }
        computerTab[cid] = tab
        if path != base {
            tabRevision &+= 1
            path = base
        } else {
            didNavigate?()
        }
    }

    func showFolder(_ folder: [String], on cid: String) {
        guard filesPath[cid] != folder else { return }
        filesPath[cid] = folder
    }

    /// Ignore a late gesture after a breadcrumb tap, a tab change or a machine switch.
    func upOneFolder(on cid: String, from folder: [String]) {
        guard path.last == .computer(cid), computerTab[cid] == .files,
              !folder.isEmpty, filesPath[cid] == folder else { return }
        showFolder(Array(folder.dropLast()), on: cid)
    }

    func removeChatRoutes(_ chatId: String) {
        suspended[.chats]?.removeAll { $0 == .chat(chatId) }
        if path.contains(.chat(chatId)) { path.removeAll { $0 == .chat(chatId) } }
        else { didNavigate?() }
    }

    func revokeFolders(on computer: Computer, paths: Set<String>, agents: Set<String>) {
        let cid = computer.id
        if let folder = filesPath[cid]?.first, paths.contains(folder) { showFolder([], on: cid) }
        if let place = newChatPlace, place.cid == cid, let folder = place.folder, agents.contains(folder) {
            showNewChat = false
            clearNewChatDraft()
        }
        func revoked(_ route: Route) -> Bool {
            switch route {
            case .folder(let id, let parts), .file(let id, let parts):
                return id == cid && parts.first.map(paths.contains) == true
            default: return false
            }
        }
        suspended[.files]?.removeAll(where: revoked)
        if path.contains(where: revoked) { path.removeAll(where: revoked) }
        else { didNavigate?() }
    }

    func removeComputerRoutes(_ cid: String) {
        path.removeAll { $0.computerId == cid }
        computerTab[cid] = nil
        filesPath[cid] = nil
        if newChatPlace?.cid == cid {
            showNewChat = false
            clearNewChatDraft()
        }
    }

    /// The computer the person is in: the last computer page in the stack (nil on Home).
    var currentComputer: String? { Self.computer(in: path) }

    private static func computer(in path: [Route]) -> String? {
        for route in path.reversed() {
            if case .computer(let cid) = route { return cid }
        }
        return nil
    }

    func reset() {
        suspended = [:]
        path = []
        creation = nil
        restoredPlace = false
        showNewChat = false
        newChatPlace = nil
        newChatText = ""
        computerTab = [:]
        filesPath = [:]
        islandExpanded = false
    }
}
