import Foundation
import Observation

/// Observable catalog of computers, spaces, chats, folded sections, and per-computer presence.
@MainActor @Observable
final class ChatDirectory {
    var computers: [Computer]
    var spaces: [SpaceInfo] = []
    var personalLoaded = false
    var personalIssue: PersonalIssue?
    private(set) var loadingSessions = Set<String>()

    func setLoadingSessions(_ loading: Bool, on id: String) {
        if loading && computer(id) != nil { loadingSessions.insert(id) }
        else { loadingSessions.remove(id) }
    }
    var chatsById: [String: ChatModel] = [:]
    var chatOrder: [String] = []
    var presence: [String: Presence] = [:]
    var folded: Set<String>
    /// When the computers or their chats last came in (Home says so when it shows them offline).
    var syncedAt: Date?

    init(computers: [Computer], chats: [ChatModel], folded: Set<String>) {
        self.computers = computers
        self.folded = folded
        setChats(chats)
    }

    func computer(_ id: String) -> Computer? {
        computers.first { $0.id == id }
    }

    func chat(_ id: String) -> ChatModel? {
        chatsById[id]
    }

    var allChats: [ChatModel] {
        chatOrder.compactMap { chatsById[$0] }
    }

    func chats(on cid: String) -> [ChatModel] {
        chatOrder.compactMap { chatsById[$0] }.filter { $0.c == cid }
    }

    struct Group: Identifiable {
        let id: String
        let chats: [ChatModel]
        var projectName: String?
        var isChatsProject = false
    }

    /// Folder IDs, never display names or the composer's selection, define the scope.
    func groups(on computer: Computer, history: Bool) -> [Group] {
        let chats = chats(on: computer.id)
        guard computer.isPersonalComputer else { return [Group(id: computer.id, chats: chats)] }
        let grouped = Dictionary(grouping: chats.filter {
            $0.sessionId?.isEmpty == false && (history || !$0.historyOnly)
        }, by: \.f)
        var seen = Set<String>()
        return computer.folders.flatMap { folder -> [Group] in
            guard seen.insert(folder).inserted, let rows = grouped[folder] else { return [] }
            var sessions = Set<String>()
            let unique = rows.filter { sessions.insert($0.sessionId ?? "").inserted }
            let projects = Dictionary(grouping: unique, by: { $0.serverProject?.id })
            return projects.values.sorted {
                ($0.first?.serverProject?.rank ?? .max) < ($1.first?.serverProject?.rank ?? .max)
            }.map { items in
                guard let project = items.first?.serverProject else { return Group(id: folder, chats: items) }
                let ordered = items.sorted { ($0.serverProject?.position ?? .max) < ($1.serverProject?.position ?? .max) }
                return Group(id: "\(folder):\(project.id)", chats: ordered,
                             projectName: project.name.isEmpty ? computer.label(for: folder) : project.name,
                             isChatsProject: project.id == "home")
            }
        }
    }

    func isBusy(_ cid: String) -> Bool {
        presence[cid]?.hasWorking == true
    }

    func setChats(_ list: [ChatModel]) {
        if !ChatModel.matchesByIdentity(chatsById, list) {
            chatsById = Dictionary(uniqueKeysWithValues: list.map { ($0.id, $0) })
        }
        let nextOrder = list.map(\.id)
        if nextOrder != chatOrder {
            chatOrder = nextOrder
        }
    }

    func insertChatAtTop(_ ch: ChatModel) {
        chatsById[ch.id] = ch
        chatOrder.removeAll { $0 == ch.id }
        chatOrder.insert(ch.id, at: 0)
    }

    func removeChats(where shouldRemove: (ChatModel) -> Bool) {
        let removedIds = Set(chatsById.values.filter(shouldRemove).map(\.id))
        guard !removedIds.isEmpty else { return }
        for id in removedIds {
            chatsById[id] = nil
        }
        chatOrder.removeAll { removedIds.contains($0) }
    }

    func updateComputers(_ next: [Computer], spaces: [SpaceInfo], canDecide: (String) -> Bool) {
        self.spaces = spaces
        computers = next
        syncedAt = .now
        let ids = Set(next.map(\.id))
        loadingSessions.formIntersection(ids)
        removeChats { !ids.contains($0.c) }
        recomputePresence(canDecide: canDecide)
    }

    func mergeSessions(
        computerId cid: String,
        rows: [SessionInfo],
        openIds: Set<String>,
        canDecide: (String) -> Bool
    ) {
        let merged = ChatModel.mergeSessions(
            computerId: cid,
            rows: rows,
            existing: allChats,
            byId: chatsById,
            openIds: openIds,
            computerName: computer(cid)?.name
        )
        setChats(merged)
        syncedAt = .now
        recomputePresence(canDecide: canDecide)
    }

    func reset() {
        computers = []
        spaces = []
        chatsById = [:]
        chatOrder = []
        presence = [:]
        syncedAt = nil
        personalLoaded = false
        personalIssue = nil
        loadingSessions.removeAll()
    }
}
