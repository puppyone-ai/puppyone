import Foundation

/// Open chats run by the core: desktop's session client over the Cloud's hosted Agent. The store keeps one per
/// chat on screen and turns what it shows into the chat model the views draw.
final class ChatListener: ChatEvents, @unchecked Sendable {
    let chatId: String
    init(_ chatId: String) { self.chatId = chatId }
    func changed() {
        let id = chatId
        Task { @MainActor in Store.shared.refreshChat(id) }
    }
}

extension Store {
    /// The chat came on screen: follow it (its history, then live).
    func openChat(_ id: String) {
        guard let core, open[id] == nil, let ch = chat(id) else { return }
        let session = ch.sessionId ?? (ch.id.hasPrefix("new-") ? nil : ch.id)
        let cliId = ch.a == AgentKind.puppy.rawValue ? nil : ch.a
        do {
            open[id] = try core.openChat(
                computerId: ch.c,
                sessionId: session,
                cliId: cliId,
                model: ch.model,
                effort: ch.effort,
                events: ChatListener(id)
            )
            refreshChat(id)
        } catch {
            if let i = chats.firstIndex(where: { $0.id == id }) { chats[i].error = error.localizedDescription }
        }
    }

    /// The chat left the screen; one that is still working or waiting for approval keeps being followed.
    func closeChat(_ id: String) {
        guard let live = open[id] else { return }
        let st = chat(id)?.st
        guard st != .working && st != .approval else { return }
        live.leave()
        open[id] = nil
    }

    func refreshChat(_ id: String) {
        guard let live = open[id], let i = chats.firstIndex(where: { $0.id == id }) else { return }
        let info = live.info()
        var ch = chats[i]
        var turns = info.turns.map { Turn(core: $0) }
        if let pending = info.pendingPrompt, !turns.contains(where: { $0.u == pending && $0.live != nil }) {
            turns.append(Turn(u: pending, startedAt: .now))
        }
        if let a = info.approval, !turns.isEmpty {
            turns[turns.count - 1].ask = Ask(cmd: a.command ?? a.title, d: a.reason ?? a.cwd.map { "In \($0)" } ?? a.title)
        }
        ch.turns = turns
        ch.approvalId = info.approval?.requestId
        ch.canAllowAlways = info.approval?.canAllowAlways ?? true
        ch.st = info.approval != nil ? .approval : (info.running || info.submitting || info.pendingPrompt != nil) ? .working : .done
        if let sid = info.sessionId, ch.sessionId == nil, ch.id != sid { ch.sessionId = sid }
        if let title = info.title, !title.isEmpty { ch.t = title }
        ch.teammate = info.teammate
        ch.error = info.error
        let was = chats[i].st
        chats[i] = ch
        if was == .working && ch.st == .done { notifyDone(ch) }
        if was != .approval && ch.st == .approval { notifyNeedsYou(ch) }
        LiveActivities.sync(self)
    }

    /// Sends through the core; a chat started on this phone gets its session with its first message.
    func coreSend(_ chatId: String, text: String) {
        openChat(chatId)
        guard let live = open[chatId] else { return }
        do { try live.send(text: text) } catch {
            if let i = chats.firstIndex(where: { $0.id == chatId }) { chats[i].error = error.localizedDescription }
        }
        refreshChat(chatId)
    }

    /// Whether an approval can be answered without opening its chat (the core is following that chat now).
    func canDecide(_ chatId: String) -> Bool {
        isSample || (open[chatId] != nil && chat(chatId)?.approvalId != nil)
    }

    func coreDecide(_ chatId: String, _ d: Decision) {
        guard let live = open[chatId], let ch = chat(chatId), let request = ch.approvalId else { return }
        live.approve(requestId: request, decision: d == .once ? .once : d == .always ? .always : .deny)
        refreshChat(chatId)
    }
}

extension Turn {
    init(core t: TurnInfo) {
        self.init(u: t.prompt, steps: t.steps.map { Step(core: $0) }, a: [], mdBlocks: t.answerBlocks, tl: [],
                  startedAt: t.running ? t.startedAtMs.map { Date(timeIntervalSince1970: $0 / 1000) } ?? .now : nil)
        id = t.id
        live = t.running ? "working" : nil
        worked = t.running ? nil : t.durationMs.map { ($0 / 100).rounded() / 10 }
    }
}

extension Step {
    init(core s: StepInfo) {
        let kind: StepKind = switch s.kind {
        case .think, .wait: .think
        case .explore: .explore
        case .run: .run
        case .edit: .edit
        }
        let label = s.kind == .think ? String(localized: "Thought") : s.label
        let object = s.kind == .think ? (s.summary.split(separator: "\n").first.map(String.init) ?? "") : s.summary
        self.init(k: kind, v: label, o: object,
                  m: s.failed ? String(localized: "Failed") : s.durationMs.map { fmtSeconds(($0 / 100).rounded() / 10) },
                  list: s.items.isEmpty ? nil : s.items,
                  out: s.output.isEmpty ? (s.kind == .think && !s.summary.isEmpty ? s.summary : nil) : s.output,
                  failed: s.failed, live: s.running)
        id = s.id
    }
}
