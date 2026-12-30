import Foundation
import Observation

/// One computer's conversations. The account directory indexes the same ChatModels for Home and Search.
@MainActor @Observable
final class WorkspaceChats {
    let cid: String
    let draft = ComputerDraft()
    private(set) var refreshID = 0

    private let backend: any Backend
    private let directory: ChatDirectory
    private let preferences: Preferences
    private let pushReady: () -> Bool
    private let activityChanged: () -> Void
    @ObservationIgnored private var stopped = false
    @ObservationIgnored private var retained = Set<String>()
    var openIDs: Set<String> { Set(open.keys) }
    @ObservationIgnored var open: [String: any ChatHandle] = [:]
    @ObservationIgnored private var retiring = Set<String>()
    @ObservationIgnored private var snapshotGate = SnapshotGate()
    @ObservationIgnored private var reads = SingleFlight<String>()
    @ObservationIgnored private var readWaiters: [String: [CheckedContinuation<Void, Never>]] = [:]
    @ObservationIgnored private lazy var chatCoalescer = Coalescer<String>(window: .milliseconds(50)) { [weak self] id in
        self?.refreshChat(id)
    }

    init(cid: String, backend: any Backend, directory: ChatDirectory, preferences: Preferences,
         pushReady: @escaping () -> Bool, activityChanged: @escaping () -> Void) {
        self.cid = cid
        self.backend = backend
        self.directory = directory
        self.preferences = preferences
        self.pushReady = pushReady
        self.activityChanged = activityChanged
    }

    func refreshList() {
        refreshID &+= 1
        if directory.computer(cid)?.isCloud == true {
            backend.directory.loadSessions(computerId: cid)
        }
    }

    func mergeHistory(_ page: PersonalHistoryPage, on computer: Computer, folder: String) {
        guard !stopped, computer.id == cid else { return }
        let existing = directory.allChats
        let scoped = existing.filter { $0.c == computer.id && $0.f == folder }
        var seen = Set<String>()
        var merged: [ChatModel] = []
        var membership: [String: (id: String, name: String, rank: Int, position: Int)] = [:]
        for (rank, project) in page.projects.enumerated() {
            for (position, session) in project.sessions.enumerated() {
                membership[session] = (project.id, project.name, rank, position)
            }
        }
        let primary = Set(page.rows.map(\.id))
        for row in page.rows + page.historyOnly where row.computerId == computer.id && seen.insert(row.id).inserted {
            let key = "\(computer.id):\(folder):\(row.id)"
            let chat = scoped.first { $0.sessionId == row.id } ?? ChatModel(
                id: key, c: computer.id, f: folder, a: row.agentId, t: row.title, tm: "",
                st: row.summaryState, sessionId: row.id
            )
            chat.serverProject = membership[row.id]
            chat.historyOnly = !primary.contains(row.id)
            chat.update(fromSession: row, isOpen: open[chat.id] != nil, computerName: computer.name)
            merged.append(chat)
        }
        let keep = existing.filter { chat in
            guard chat.c == computer.id, chat.f == folder, let sid = chat.sessionId else { return true }
            return !seen.contains(sid) && (open[chat.id] != nil || !page.complete)
        }
        directory.setChats((keep + merged).sorted { ($0.updated ?? .distantFuture) > ($1.updated ?? .distantFuture) })
    }

    func openChat(_ id: String) {
        guard !stopped else { return }
        retiring.remove(id)
        guard open[id] == nil, let ch = directory.chat(id), ch.c == cid else { return }
        do {
            open[id] = try backend.chats.openChat(chat: ch) { [weak self] in
                self?.chatCoalescer.schedule(id)
            }
            refreshChat(id)
        } catch {
            ch.error = error.localizedDescription
        }
    }

    /// Opens the chat afresh: its first read failed and the person asked again.
    func reopenChat(_ id: String) {
        invalidate(id)
        directory.chat(id)?.error = nil
        openChat(id)
    }

    func closeChat(_ id: String) {
        guard open[id] != nil else { return }
        let st = directory.chat(id)?.st
        guard st != .working && st != .approval && st != .queued else {
            retiring.insert(id)
            return
        }
        invalidate(id)
    }

    func invalidate(_ id: String) {
        retiring.remove(id)
        chatCoalescer.cancel(id)
        reads.dropPending(id)
        snapshotGate.invalidate(for: id)
        open.removeValue(forKey: id)?.leave()
    }

    func shutdown() {
        stopped = true
        chatCoalescer.cancelAll()
        reads.dropAllPending()
        snapshotGate.invalidateAll()
        open.values.forEach { $0.leave() }
        open.removeAll()
        retiring.removeAll()
        retained.removeAll()
        draft.picker.stop(clear: true)
    }

    /// A covered or parked conversation is still in the navigation history.
    /// Only a real pop ends the reading session. Busy chats finish in the background.
    func retain(_ ids: Set<String>) {
        for id in retained.subtracting(ids) {
            directory.chat(id)?.readingOffset = nil
            directory.chat(id)?.readingTurn = nil
            closeChat(id)
        }
        retained = ids
    }

    func changed(_ id: String, immediate: Bool) {
        if immediate { refreshChat(id) }
        else { chatCoalescer.schedule(id) }
    }

    func refreshChat(_ id: String) {
        Task { [weak self] in
            await self?.refreshChatAsync(id)
        }
    }

    /// Reads the chat and applies it; returns once a read that started after this call is applied.
    ///
    /// At most one read per chat runs at a time. Calls that arrive meanwhile collapse into one
    /// follow-up read and wait for it, so slow bridge reads never queue up behind each other.
    func refreshChatAsync(_ id: String) async {
        guard reads.start(id) else {
            await withCheckedContinuation { readWaiters[id, default: []].append($0) }
            return
        }
        repeat {
            let covered = readWaiters.removeValue(forKey: id) ?? []
            await readAndApply(id)
            covered.forEach { $0.resume() }
        } while reads.finish(id)
        // The follow-up read was dropped (chat closed or signed out): release whoever waited for it.
        readWaiters.removeValue(forKey: id)?.forEach { $0.resume() }
    }

    private func readAndApply(_ id: String) async {
        guard !stopped, let live = open[id] ?? backend.chats.existingChatHandle(id) else { return }
        let gen = snapshotGate.begin(for: id)
        let snap = await live.snapshot()
        applySnapshot(snap, for: id, generation: gen)
    }

    func applySnapshot(_ snap: ChatSnapshot, for id: String, generation: UInt64) {
        guard snapshotGate.isCurrent(generation, for: id), let ch = directory.chat(id), ch.c == cid else {
            ChatSignpost.snapshotDiscarded()
            return
        }
        ChatSignpost.measureMainRefresh {
            let before = ch.activityDigest
            let was = ch.st
            let compName = directory.computer(ch.c)?.name
            ChatSignpost.measureChatApply {
                ch.apply(snap, computerName: compName)
            }
            if was == .working && ch.st == .done && ch.error == nil {
                Notifications.notifyDone(ch, enabled: preferences.notifyFinish && !pushReady())
                if backend.chats.syncsRemoteHistory { backend.directory.loadSessions(computerId: ch.c) }
            }
            if ch.st == .approval && (was != .approval || before.requestId != ch.approvalId) {
                Notifications.notifyNeedsYou(ch, enabled: preferences.notifyNeedsMe && !pushReady())
            }
            if ch.st == .done && retiring.contains(id) { closeChat(id) }
            if before != ch.activityDigest {
                activityChanged()
            }
        }
    }

    func refreshHistory() {
        // Invalidate saved histories (including a paused approval reader).
        // Only a settled live feed may be replaced; never replay a send.
        if backend.chats.syncsRemoteHistory {
            for id in Array(open.keys) {
                guard let chat = directory.chat(id), chat.st != .draft,
                      chat.sessionId != nil || !id.hasPrefix("new-") else { continue }
                if (open[id] as? any ChatSelection)?.refreshHistory() != true, chat.st == .done, chat.error == nil {
                    reopenChat(id)
                }
            }
        }
    }

    /// True means accepted locally, not delivered to the Host.
    @discardableResult
    func send(_ ch: ChatModel, text: String, attachments: [String]) -> Bool {
        guard !stopped, ch.c == cid else { return false }
        let chatId = ch.id
        openChat(chatId)
        guard let live = open[chatId] ?? backend.chats.existingChatHandle(chatId) else { return false }
        do {
            try live.send(text: text, attachments: attachments)
        } catch {
            ch.error = (error as? MobileError)?.text ?? error.localizedDescription
            return false
        }
        if ch.st == .draft || ch.t == "New chat" { ch.t = String(text.prefix(40)) }
        ch.updated = .now
        ch.tm = Chat.compactTime(.now)
        refreshChat(chatId)
        return true
    }

    func retryRefused(_ chat: ChatModel, requestId: String) {
        guard !stopped, chat.c == cid, directory.chat(chat.id) === chat, !chat.teammate,
              directory.computer(cid)?.canSend(in: chat.f) == true,
              let handle = open[chat.id] as? ChatSubmissionRetry else { return }
        do {
            try handle.retryRefused(requestId: requestId)
            refreshChat(chat.id)
        } catch {
            chat.error = (error as? MobileError)?.text ?? error.localizedDescription
        }
    }

    func stop(_ chatId: String) {
        (open[chatId] ?? backend.chats.existingChatHandle(chatId))?.stop()
        refreshChat(chatId)
    }

    func decide(_ chatId: String, _ d: Decision, requestId: String? = nil) {
        guard let live = open[chatId] ?? backend.chats.existingChatHandle(chatId),
              let chat = directory.chat(chatId), chat.approvalActions?.permits(d) == true,
              let req = chat.approvalId,
              requestId == req || (requestId == nil && !backend.chats.syncsRemoteHistory) else {
            return
        }
        live.approve(requestId: req, decision: d)
        refreshChat(chatId)
    }

    func setAgent(_ id: String, _ agent: AgentKind, model: String?, effort: String? = nil) {
        guard !stopped, let ch = directory.chat(id), ch.c == cid else { return }
        if backend.chats.syncsRemoteHistory {
            guard let selection = open[id] as? any ChatSelection,
                  selection.choose(cliId: agent == .puppy ? nil : agent.rawValue, model: model, effort: effort) else { return }
        }
        ch.a = agent.rawValue
        ch.model = model
        ch.effort = effort
        ch.recomputePreview(computerName: directory.computer(ch.c)?.name)
        backend.agents?.selectPersonalAgent(
            computerId: ch.c,
            cliId: agent == .puppy ? nil : agent.rawValue,
            model: model,
            effort: effort
        )
    }
}
