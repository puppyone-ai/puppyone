import Foundation
import Observation

/// Observable model for a single chat.
/// List rows subscribe only to summary fields; `ChatView` subscribes to `turns` and `expandedSteps`.
@MainActor @Observable
final class ChatModel: Identifiable {
    // MARK: Summary fields (for list rows)
    /// Local identity for navigation, view state and open handles. Never sent to the server.
    let id: String
    let c: String
    let admission: String
    var f: String?
    var a: String
    var model: String?
    var replyModelLabel: String?
    var effort: String?
    var serverMode: String?
    var t: String
    var tm: String
    var st: ChatState
    // A directory summary may draw a badge but cannot grant controls or a Live Activity.
    var directoryOnly = false
    /// Retained on the Host for history, without a sidebar membership.
    var historyOnly = false
    /// A display group cannot replace the folder grant (`f`) for files, sends or restore.
    var serverProject: (id: String, name: String, rank: Int, position: Int)?
    var previewText: String
    var alwaysAllow: Bool
    var sessionId: String?
    var approvalId: String?
    var needsAnswer = false
    var teammate: Bool
    var error: String?
    /// The message on its way out waits for the computer (waking, then its Host).
    var reaching: Reaching?
    /// Its saved conversation has been read once (or there was none to read).
    var historyLoaded = false
    var updated: Date?
    var owner: String?
    var shared: Bool

    // MARK: Turns (for ChatView)
    var turns: [Turn]

    // Switching tabs pops the view, not its unsent reply.
    var replyDraft = ""
    var replyAttachments: [String] = []
    /// Measured inside the turn. A lazy stack can estimate a different height for earlier answers on re-entry.
    @ObservationIgnored var readingOffset: CGPoint?
    @ObservationIgnored var readingTurn: (id: String, distance: CGFloat)?

    // MARK: UI expansion state (persists across visits)
    var expandedSteps: Set<String> = []

    var agent: AgentKind { AgentKind(rawValue: a) ?? .puppy }
    var folderName: String { f.map { String($0.split(separator: "/").last ?? "") } ?? "Home folder" }

    init(
        id: String,
        c: String,
        admission: String? = nil,
        f: String? = nil,
        a: String,
        model: String? = nil,
        effort: String? = nil,
        t: String,
        tm: String,
        st: ChatState,
        turns: [Turn] = [],
        alwaysAllow: Bool = false,
        sessionId: String? = nil,
        approvalId: String? = nil,
        teammate: Bool = false,
        error: String? = nil,
        updated: Date? = nil,
        owner: String? = nil,
        shared: Bool = false,
        computerName: String? = nil
    ) {
        self.id = id
        self.c = c
        self.admission = admission ?? c
        self.f = f
        self.a = a
        self.model = model
        self.effort = effort
        self.t = t
        self.tm = tm
        self.st = st
        self.alwaysAllow = alwaysAllow
        self.sessionId = sessionId
        self.approvalId = approvalId
        self.teammate = teammate
        self.error = error
        self.updated = updated
        self.owner = owner
        self.shared = shared
        self.turns = turns
        self.previewText = Self.computePreview(
            state: st,
            agent: AgentKind(rawValue: a) ?? .puppy,
            owner: owner,
            lastTurn: Self.activityTurn(in: turns, state: st),
            computerName: computerName
        )
    }

    convenience init(chat: Chat, computerName: String? = nil) {
        self.init(
            id: chat.id,
            c: chat.c,
            f: chat.f,
            a: chat.a,
            model: chat.model,
            effort: chat.effort,
            t: chat.t,
            tm: chat.tm,
            st: chat.st,
            turns: chat.turns,
            alwaysAllow: chat.alwaysAllow,
            sessionId: chat.sessionId,
            approvalId: chat.approvalId,
            teammate: chat.teammate,
            error: chat.error,
            updated: chat.updated,
            owner: chat.owner,
            shared: chat.shared,
            computerName: computerName
        )
    }

    convenience init(session v: SessionInfo, localId: String = UUID().uuidString, admission: String? = nil,
                     folder: String? = nil, computerName: String? = nil) {
        let updated = Chat.parseDate(v.updatedAt)
        self.init(
            id: localId,
            c: v.computerId,
            admission: admission,
            f: folder,
            a: folder == nil ? AgentKind(cloudId: v.agentId).rawValue : v.agentId,
            model: nil,
            t: v.title,
            tm: updated.map(Chat.compactTime) ?? "",
            st: v.summaryState,
            turns: [],
            sessionId: v.id,
            updated: updated,
            owner: v.ownerName,
            shared: v.shared,
            computerName: computerName
        )
        directoryOnly = true
    }

    func toggleStep(_ key: String) {
        if expandedSteps.contains(key) {
            expandedSteps.remove(key)
        } else {
            expandedSteps.insert(key)
        }
    }

    func expandedKeys(forTurn index: Int) -> Set<String> {
        let prefix = "\(index):"
        return Set(expandedSteps.filter { $0.hasPrefix(prefix) })
    }

    /// Later queued messages cannot own a pending approval or live tools.
    var activityTurn: Turn? { Self.activityTurn(in: turns, state: st) }

    var approvalActions: ApprovalActions? {
        guard st == .approval, approvalId != nil, !directoryOnly, !teammate else { return nil }
        return activityTurn?.ask?.actions
    }

    private static func activityTurn(in turns: [Turn], state: ChatState) -> Turn? {
        if state == .approval { return turns.last(where: { $0.ask != nil }) }
        if state == .queued { return turns.last(where: { $0.queued }) ?? turns.last }
        if state == .working {
            return turns.last(where: { $0.live != nil && !$0.queued }) ?? turns.last(where: { !$0.queued })
        }
        return turns.last
    }

    func recomputePreview(computerName: String?) {
        let next = Self.computePreview(
            state: st,
            agent: agent,
            owner: owner,
            lastTurn: activityTurn,
            computerName: computerName
        )
        if next != previewText {
            previewText = next
        }
    }

    static func computePreview(
        state: ChatState,
        agent: AgentKind,
        owner: String?,
        lastTurn t: Turn?,
        computerName: String?
    ) -> String {
        switch state {
        case .working:
            if let s = t?.steps.last { return "\(s.v) \(s.o)" }
            return String(localized: "Thinking…")
        case .approval:
            if let cmd = t?.ask?.cmd { return String(localized: "Wants to run \(cmd)") }
        case .queued:
            if t?.waitingForComputer == false { return String(localized: "Waiting") }
            return String(localized: "Waiting for \(computerName ?? "the computer")")
        default: break
        }
        if let a = t?.a.first(where: { $0.t == "p" || $0.t == "li" }) { return plain(a.text) }
        if let md = t?.mdBlocks.lazy.compactMap({ $0.previewPlainText }).first(where: { !$0.isEmpty }) { return md }
        if let owner { return "\(agent.name) · \(owner)" }
        return agent.name
    }

    private static func plain(_ s: String) -> String {
        s.replacingOccurrences(of: "**", with: "").replacingOccurrences(of: "`", with: "")
    }

    var activityDigest: ChatActivityDigest {
        ChatActivityDigest(
            state: st,
            title: t,
            lastStep: activityTurn?.steps.last.map { "\($0.v) \($0.o)" },
            approvalCmd: st == .approval ? activityTurn?.ask?.cmd : nil,
            requestId: approvalId,
            actions: approvalActions,
            needsAnswer: needsAnswer
        )
    }

    /// Applies a refreshed `ChatSnapshot` in place without mutating `AppStore`'s chat collections.
    func apply(_ snap: ChatSnapshot, computerName: String?) {
        if let sid = snap.sessionId {
            guard !sid.isEmpty, sessionId == nil || sid == sessionId else { return }
            if sessionId == nil { sessionId = sid }
        }
        if directoryOnly && snap.loading && snap.approvalId == nil && snap.error == nil && snap.state == .done { return }
        directoryOnly = false
        if turns != snap.turns { turns = snap.turns }
        if approvalId != snap.approvalId { approvalId = snap.approvalId }
        if needsAnswer != snap.needsAnswer { needsAnswer = snap.needsAnswer }
        if st != snap.state { st = snap.state }
        if let title = snap.title, !title.isEmpty, t != title { t = title }
        if let timeLabel = snap.timeLabel, !timeLabel.isEmpty, tm != timeLabel { tm = timeLabel }
        if teammate != snap.teammate { teammate = snap.teammate }
        if error != snap.error { error = snap.error }
        if reaching != snap.reaching { reaching = snap.reaching }
        if !snap.loading && !historyLoaded { historyLoaded = true }
        recomputePreview(computerName: computerName)
    }

    /// Updates summary fields from a fetched `SessionInfo` in place, writing only changed properties.
    func update(fromSession row: SessionInfo, isOpen: Bool, computerName: String?, personal: Bool = false) {
        let nextUpdated = Chat.parseDate(row.updatedAt)
        let nextTm = nextUpdated.map(Chat.compactTime) ?? tm
        if isOpen {
            if t.isEmpty && !row.title.isEmpty { t = row.title }
        } else {
            if t != row.title { t = row.title }
            applySummary(row)
            let nextAgent = personal ? row.agentId : AgentKind(cloudId: row.agentId).rawValue
            if a != nextAgent { a = nextAgent }
        }
        if owner != row.ownerName { owner = row.ownerName }
        if shared != row.shared { shared = row.shared }
        if updated != nextUpdated { updated = nextUpdated }
        if tm != nextTm { tm = nextTm }
        recomputePreview(computerName: computerName)
    }

    private func applySummary(_ row: SessionInfo) {
        if st != row.summaryState { st = row.summaryState }
        if approvalId != nil { approvalId = nil }
        if !directoryOnly { directoryOnly = true }
    }

    /// Only Rust decides whether to keep, replace, or withdraw a row. Native state
    /// retains focus, transcript, scroll position and unsent text for the chosen identity.
    static func mergeSessions(
        computerId cid: String,
        rows: [SessionInfo],
        existing: [ChatModel],
        byId existingById: [String: ChatModel],
        openIds: Set<String>,
        computerName: String?,
        admission: String? = nil,
        folder: String? = nil,
        status: DirectoryStatus = .complete,
        projects: [PersonalChatProject] = [],
        primaryCount: Int? = nil
    ) -> [ChatModel] {
        let scope = admission ?? cid
        func belongs(_ chat: ChatModel) -> Bool {
            chat.c == cid && (folder == nil || chat.f == folder)
        }
        let previous = existing.filter { belongs($0) }.map {
            SessionAnchor(localId: $0.id, admission: $0.admission, sessionId: $0.sessionId,
                          open: openIds.contains($0.id),
                          hasDraft: !$0.replyDraft.isEmpty || !$0.replyAttachments.isEmpty)
        }
        let plan = reconcileChatDirectory(
            computerId: cid, admission: scope, previous: previous,
            rows: rows.map { ListedSession(computerId: $0.computerId, sessionId: $0.id) },
            status: status
        )
        var membership: [String: (id: String, name: String, rank: Int, position: Int)] = [:]
        for (rank, project) in projects.enumerated() {
            for (position, session) in project.sessions.enumerated() {
                membership[session] = (project.id, project.name, rank, position)
            }
        }
        let merged = plan.compactMap { placement -> ChatModel? in
            let cached = existingById[placement.localId]
            guard let index = placement.index.map(Int.init) else { return cached }
            let row = rows[index]
            let chat = cached ?? ChatModel(session: row, localId: placement.localId, admission: scope,
                                            folder: folder, computerName: computerName)
            if cached != nil {
                chat.update(fromSession: row, isOpen: placement.open, computerName: computerName,
                            personal: folder != nil)
            }
            if let primaryCount {
                chat.serverProject = membership[row.id]
                chat.historyOnly = index >= primaryCount
            }
            return chat
        }
        let now = Date.now
        let others = existing.filter { !belongs($0) }
        return (others + merged).sorted { ($0.updated ?? now) > ($1.updated ?? now) }
    }

    /// True when `current` already contains the exact same `ChatModel` instances by reference.
    static func matchesByIdentity(_ current: [String: ChatModel], _ list: [ChatModel]) -> Bool {
        guard current.count == list.count else { return false }
        return list.allSatisfy { current[$0.id] === $0 }
    }
}

/// Compact fingerprint of chat fields that affect Presence and Live Activities.
struct ChatActivityDigest: Equatable {
    var state: ChatState
    var title: String
    var lastStep: String?
    var approvalCmd: String?
    var requestId: String?
    var actions: ApprovalActions?
    var needsAnswer: Bool
}

extension SessionInfo {
    var summaryState: ChatState {
        switch activity {
        case .working: .working
        case .needsReview: .approval
        case nil: .done
        }
    }
}

private extension MdBlockInfo {
    var previewPlainText: String? {
        guard case .paragraph(let spans, _, _) = self else { return nil }
        return spans.map(\.text).joined().trimmingCharacters(in: .whitespacesAndNewlines)
    }
}
