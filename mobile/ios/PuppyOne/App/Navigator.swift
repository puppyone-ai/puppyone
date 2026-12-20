import Foundation
import Observation

/// Observable navigation stack and transient UI chrome state (sheets, a computer's tab and folder, screen island).
@MainActor @Observable
final class Navigator {
    var path: [Route] = [] {
        didSet {
            if path != oldValue {
                navigationRevision &+= 1
                tookOver.removeAll()
                if let previous = Self.computer(in: oldValue), previous != currentComputer {
                    stopAgentPicker(on: previous)
                }
            }
        }
    }
    private(set) var navigationRevision: UInt64 = 0
    @ObservationIgnored private var drafts: [String: ComputerDraft] = [:]
    private var creation: String?

    func draft(for cid: String) -> ComputerDraft {
        if let draft = drafts[cid] { return draft }
        let draft = ComputerDraft()
        drafts[cid] = draft
        return draft
    }

    func beginCreation(_ operation: String) -> UInt64 {
        creation = operation
        return navigationRevision
    }

    func finishCreation(_ id: String, operation: String, revision: UInt64) {
        guard creation == operation, navigationRevision == revision, path.last == .newComputer else { return }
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
    /// The folder new chats on each computer's Chats tab open in (first folder if unset).
    var chatFolder: [String: String] = [:]
    /// The folder each computer's Files tab is in, so it is still there after a chat or another tab.
    var filesPath: [String: [String]] = [:]
    var islandExpanded = false
    @ObservationIgnored var releaseInput: ((String) -> Void)?
    var tookOver: Set<String> = [] {
        didSet { for id in oldValue.subtracting(tookOver) { releaseInput?(id) } }
    }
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
            path.removeSubrange((i + 1)...)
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

    func stopAgentPicker(on cid: String, clear: Bool = false) {
        drafts[cid]?.picker.stop(clear: clear)
    }

    func selectChatFolder(_ folder: String?, on computer: Computer) {
        let cid = computer.id
        draft(for: cid).switchFolder(from: computer.validFolder(chatFolder[cid]), to: folder)
        chatFolder[cid] = folder
    }

    func selectTab(_ tab: ComputerTab, on cid: String) {
        if tab != .screen { tookOver.remove(cid) }
        islandExpanded = false
        if !path.contains(.computer(cid)) {
            // A direct chat/file link can enter this computer without a parent page.
            while let route = path.last {
                if case .chat = route { path.removeLast() }
                else if route.computerId == cid { path.removeLast() }
                else { break }
            }
        }
        openComputer(cid, tab: tab)
    }

    func showFolder(_ folder: [String], on cid: String) {
        guard filesPath[cid] != folder else { return }
        filesPath[cid] = folder
        drafts[cid]?.files = ""
    }

    /// Ignore a late gesture after a breadcrumb tap, a tab change or a machine switch.
    func upOneFolder(on cid: String, from folder: [String]) {
        guard path.last == .computer(cid), computerTab[cid] == .files,
              !folder.isEmpty, filesPath[cid] == folder else { return }
        showFolder(Array(folder.dropLast()), on: cid)
    }

    func toggleTakeOver(_ cid: String) {
        if tookOver.contains(cid) {
            tookOver.remove(cid)
        } else {
            tookOver.insert(cid)
        }
    }

    func removeChatRoutes(_ chatId: String) {
        path.removeAll { $0 == .chat(chatId) }
    }

    func revokeFolders(on computer: Computer, paths: Set<String>, agents: Set<String>) {
        let cid = computer.id
        if let folder = filesPath[cid]?.first, paths.contains(folder) { showFolder([], on: cid) }
        let current = computer.validFolder(chatFolder[cid])
        drafts[cid]?.revoke(agents.union(paths), current: current)
        if let selected = current, agents.contains(selected) {
            // Retain the invalid selection until the person explicitly picks a new grant.
            chatFolder[cid] = selected
        }
        if let place = newChatPlace, place.cid == cid, let folder = place.folder, agents.contains(folder) {
            showNewChat = false
            clearNewChatDraft()
        }
        path.removeAll { route in
            switch route {
            case .folder(let id, let parts), .file(let id, let parts):
                return id == cid && parts.first.map(paths.contains) == true
            default: return false
            }
        }
    }

    func removeComputerRoutes(_ cid: String) {
        path.removeAll { $0.computerId == cid }
        drafts[cid] = nil
        computerTab[cid] = nil
        filesPath[cid] = nil
        chatFolder[cid] = nil
        tookOver.remove(cid)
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
        path = []
        drafts = [:]
        creation = nil
        restoredPlace = false
        showNewChat = false
        newChatPlace = nil
        newChatText = ""
        computerTab = [:]
        chatFolder = [:]
        filesPath = [:]
        islandExpanded = false
        tookOver = []
    }
}
