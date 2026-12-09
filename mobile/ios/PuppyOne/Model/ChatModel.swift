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
    var effort: String?
    var t: String
    var tm: String
    var st: ChatState
    var previewText: String
    var alwaysAllow: Bool
    var sessionId: String?
    var approvalId: String?
    var canAllowAlways: Bool
    var teammate: Bool
    var error: String?
    var updated: Date?
    var owner: String?
    var shared: Bool

    // MARK: Turns (for ChatView)
    var turns: [Turn]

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
        canAllowAlways: Bool = true,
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
        self.canAllowAlways = canAllowAlways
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
            lastTurn: turns.last,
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
            canAllowAlways: chat.canAllowAlways,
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
            a: AgentKind(agentId: v.agentId).rawValue,
            model: nil,
            t: v.title,
            tm: updated.map(Chat.compactTime) ?? "",
            st: .done,
            turns: [],
            updated: updated,
            owner: v.ownerName,
            shared: v.shared,
            computerName: computerName
        )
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

    func recomputePreview(computerName: String?) {
        let next = Self.computePreview(
            state: st,
            agent: agent,
            owner: owner,
            lastTurn: turns.last,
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
}

private extension MdBlockInfo {
    var previewPlainText: String? {
        guard case .paragraph(let spans, _, _) = self else { return nil }
        return spans.map(\.text).joined().trimmingCharacters(in: .whitespacesAndNewlines)
    }
}
