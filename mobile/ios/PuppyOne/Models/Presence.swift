import Foundation

/// What a computer is up to, said once: the dot and line under its name, the badge on its screen.
struct Presence: Equatable {
    enum Tone: Equatable { case need, live, asleep, off, boot, on }
    var tone: Tone
    /// The whole line, on the computer's page.
    var text: String
    /// The short one, under a tile on Home.
    var short: String
    /// Whether any chat on this computer is actively working.
    var hasWorking: Bool = false
    /// Summary of the highlighted chat (needing approval or working), without holding full turns.
    var chatId: String?
    var agent: AgentKind?
    var chatTitle: String?
    var approvalCommand: String?
    var workingStep: String?
    var canDecideApproval: Bool = false

    static let empty = Presence(tone: .on, text: "", short: "")
}

extension ChatDirectory {
    /// Recomputes `presence` for every computer; skips publishing when unchanged.
    func recomputePresence(canDecide: (String) -> Bool) {
        var byComputer: [String: [ChatModel]] = [:]
        for ch in allChats {
            byComputer[ch.c, default: []].append(ch)
        }
        var next: [String: Presence] = [:]
        next.reserveCapacity(computers.count)
        for c in computers {
            next[c.id] = computePresence(for: c, chats: byComputer[c.id] ?? [], canDecide: canDecide)
        }
        if next != presence {
            presence = next
        }
    }

    private func computePresence(for c: Computer, chats mine: [ChatModel], canDecide: (String) -> Bool) -> Presence {
        let hasWorking = mine.contains { $0.st == .working }
        if c.isPersonalComputer {
            if c.paused { return Presence(tone: .off, text: "Access paused", short: "Paused") }
            if c.status == .offline { return Presence(tone: .off, text: c.statusText, short: "Offline") }
            if c.noPaths { return Presence(tone: .on, text: "Online · No folders shared", short: "Online") }
            if mine.isEmpty { return Presence(tone: .on, text: "Online", short: "Online") }
        }
        switch c.status {
        case .creating, .waking, .restarting:
            return Presence(tone: .boot, text: c.status.label, short: c.status.label, hasWorking: hasWorking)
        default: break
        }
        if let ask = mine.first(where: { $0.st == .approval }) {
            let canDecideNow = canDecide(ask.id)
            return Presence(
                tone: .need,
                text: String(localized: "\(ask.agent.name) needs you"),
                short: String(localized: "Needs you"),
                hasWorking: hasWorking,
                chatId: ask.id,
                agent: ask.agent,
                chatTitle: ask.t,
                approvalCommand: ask.activityTurn?.ask?.cmd,
                canDecideApproval: canDecideNow
            )
        }
        if let work = mine.first(where: { $0.st == .working }) {
            let step = work.activityTurn?.steps.last.map { "\($0.v) \($0.o)" } ?? work.t
            return Presence(
                tone: .live,
                text: String(localized: "\(work.agent.name) is working"),
                short: String(localized: "Working"),
                hasWorking: true,
                chatId: work.id,
                agent: work.agent,
                chatTitle: work.t,
                workingStep: step
            )
        }
        if let issue = c.computeIssue {
            return Presence(tone: .off, text: c.statusText, short: issue)
        }
        if c.isCloud && [.unknown, .notCreated, .pausing, .retained].contains(c.status) {
            return Presence(tone: .off, text: c.statusText, short: c.status.label)
        }
        if c.status == .asleep {
            return Presence(tone: .asleep, text: String(localized: "Asleep · wakes when you send"), short: String(localized: "Asleep"))
        }
        if c.status == .offline {
            return Presence(tone: .off, text: c.statusText, short: String(localized: "Offline"))
        }
        // Idle: the page shows just the name. Whether it is a cloud computer or your own needn't be said.
        let count = mine.count == 1 ? String(localized: "1 chat") : String(localized: "\(mine.count) chats")
        return Presence(
            tone: .on,
            text: "",
            short: mine.first?.tm.nilIfEmpty ?? (mine.isEmpty ? String(localized: "No chats") : count)
        )
    }
}

private extension String { var nilIfEmpty: String? { isEmpty ? nil : self } }
