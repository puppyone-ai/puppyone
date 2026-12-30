import Foundation
import Observation

/// Observable model for a single chat.
/// List rows subscribe only to summary fields; `ChatView` subscribes to `turns` and `expandedSteps`.
@MainActor @Observable
final class ChatModel: Identifiable {
    // MARK: Summary fields (for list rows)
    let id: String
    let c: String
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

    convenience init(session v: SessionInfo, computerName: String? = nil) {
        let updated = Chat.parseDate(v.updatedAt)
        self.init(
            id: v.id,
            c: v.computerId,
            f: nil,
            a: AgentKind(cloudId: v.agentId).rawValue,
            model: nil,
            t: v.title,
            tm: updated.map(Chat.compactTime) ?? "",
            st: v.summaryState,
            turns: [],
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
        if directoryOnly && snap.loading && snap.approvalId == nil && snap.error == nil && snap.state == .done { return }
        directoryOnly = false
        if turns != snap.turns { turns = snap.turns }
        if approvalId != snap.approvalId { approvalId = snap.approvalId }
        if needsAnswer != snap.needsAnswer { needsAnswer = snap.needsAnswer }
        if st != snap.state { st = snap.state }
        if let sid = snap.sessionId, sessionId == nil, id != sid { sessionId = sid }
        if let title = snap.title, !title.isEmpty, t != title { t = title }
        if let timeLabel = snap.timeLabel, !timeLabel.isEmpty, tm != timeLabel { tm = timeLabel }
        if teammate != snap.teammate { teammate = snap.teammate }
        if error != snap.error { error = snap.error }
        if reaching != snap.reaching { reaching = snap.reaching }
        if !snap.loading && !historyLoaded { historyLoaded = true }
        recomputePreview(computerName: computerName)
    }

    /// Updates summary fields from a fetched `SessionInfo` in place, writing only changed properties.
    func update(fromSession row: SessionInfo, isOpen: Bool, computerName: String?) {
        let nextUpdated = Chat.parseDate(row.updatedAt)
        let nextTm = nextUpdated.map(Chat.compactTime) ?? tm
        if isOpen {
            if t.isEmpty && !row.title.isEmpty { t = row.title }
        } else {
            if t != row.title { t = row.title }
            applySummary(row)
            let nextAgent = row.computerId.hasPrefix("device:") ? row.agentId : AgentKind(cloudId: row.agentId).rawValue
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

    /// Merges fetched `SessionInfo` rows for one computer with existing chats in place,
    /// preserving object identity and UI state (`expandedSteps`, loaded turns) for known ids.
    static func mergeSessions(
        computerId cid: String,
        rows: [SessionInfo],
        existing: [ChatModel],
        byId existingById: [String: ChatModel],
        openIds: Set<String>,
        computerName: String?
    ) -> [ChatModel] {
        var seen = Set<String>()
        let rows = rows.filter { row in
            row.computerId == cid && seen.insert(row.id).inserted && (existingById[row.id]?.c ?? cid) == cid
        }
        let rowsById = Dictionary(uniqueKeysWithValues: rows.map { ($0.id, $0) })
        let local = existing.filter { chat in
            guard chat.c == cid, chat.id.hasPrefix("new-") else { return false }
            guard let sid = chat.sessionId else { return true }
            return rowsById[sid] != nil || openIds.contains(chat.id) || chat.st == .working || chat.st == .approval
        }
        let claimed = Set(local.compactMap(\.sessionId))
        var fresh: [ChatModel] = []
        fresh.reserveCapacity(rows.count)
        for row in rows where !claimed.contains(row.id) {
            if let reused = existingById[row.id] {
                reused.update(fromSession: row, isOpen: openIds.contains(reused.id), computerName: computerName)
                fresh.append(reused)
            } else {
                fresh.append(ChatModel(session: row, computerName: computerName))
            }
        }
        for ch in local {
            if let sid = ch.sessionId, let row = rowsById[sid] {
                if !openIds.contains(ch.id) {
                    ch.applySummary(row)
                    ch.recomputePreview(computerName: computerName)
                }
                let nextUpdated = Chat.parseDate(row.updatedAt)
                let nextTm = nextUpdated.map(Chat.compactTime) ?? ch.tm
                if ch.updated != nextUpdated { ch.updated = nextUpdated }
                if ch.tm != nextTm { ch.tm = nextTm }
            }
        }
        // A chat still on screen or following a live turn owns a handle. Keep
        // it until close; the next reconciliation can then remove its row.
        fresh += existing.filter {
            $0.c == cid && !$0.id.hasPrefix("new-") && openIds.contains($0.id) && rowsById[$0.id] == nil
        }
        let others = existing.filter { $0.c != cid }
        // Undated chats (new drafts) sort as "now". Take the time once: reading `.now` inside the
        // comparator gave every comparison a different answer and shuffled undated chats. `sorted`
        // is stable, so equal times keep the order they already had.
        let now = Date.now
        return (others + local + fresh).sorted { ($0.updated ?? now) > ($1.updated ?? now) }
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
