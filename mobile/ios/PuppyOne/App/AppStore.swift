import Foundation
import Observation

/// Root coordinator composing `Navigator`, `Preferences`, `ChatDirectory`, and routing `Backend` events.
@MainActor @Observable
final class AppStore: BackendSink {
    static func live() -> AppStore {
        AppStore(backend: CoreBackend(), preferences: Preferences())
    }

    static func sample() -> AppStore {
        AppStore(backend: SampleBackend(), preferences: Preferences.ephemeral())
    }

    #if DEBUG
    static func byoDemo(mode: String) -> AppStore {
        AppStore(backend: CoreBackend.byoDemo(mode: mode), preferences: Preferences.ephemeral())
    }
    #endif

    @ObservationIgnored let backend: any Backend
    @ObservationIgnored let navigator: Navigator
    @ObservationIgnored let preferences: Preferences
    @ObservationIgnored let directory: ChatDirectory

    @ObservationIgnored var open: [String: any ChatHandle] = [:]
    @ObservationIgnored var retiring = Set<String>()
    @ObservationIgnored var pushToken: String?
    @ObservationIgnored var pushRevision = 0
    @ObservationIgnored var pushReady = false
    @ObservationIgnored var signingOut = false
    @ObservationIgnored var snapshotGate = SnapshotGate()
    @ObservationIgnored var reads = SingleFlight<String>()
    @ObservationIgnored private var readWaiters: [String: [CheckedContinuation<Void, Never>]] = [:]
    @ObservationIgnored lazy var chatCoalescer = Coalescer<String>(window: .milliseconds(50)) { [weak self] id in
        self?.refreshChat(id)
    }

    var capabilities: Capabilities { Capabilities(backend) }
    var account: AccountInfo?
    var signInURL: URL?
    var loadState: LoadState
    var startError: String?
    var signedIn: Bool
    var user: UserInfo
    var plan: PlanInfo?
    var shapes: [String: ShapeInfo]
    var shapeOrder: [String]
    /// The Hall of Fame a new cloud computer comes from, in order.
    var pickerOrder: [String]
    var quietColors: [String]

    var filesState: [String: FilesState] = [:]
    var screens: [String: ScreenFeed] = [:]
    var computerAgents: [String: ComputerAgentsInfo] = [:]
    var copiedDeviceCode: String?

    init(backend: any Backend, preferences: Preferences? = nil) {
        self.backend = backend
        self.navigator = Navigator()
        self.preferences = preferences ?? Preferences()
        let initial = backend.initialState
        self.directory = ChatDirectory(
            computers: initial.computers,
            chats: initial.chats,
            folded: initial.foldedComputers
        )
        self.startError = initial.startError
        self.loadState = initial.loadState
        self.signedIn = initial.signedIn
        self.account = initial.account
        self.user = initial.user
        self.plan = initial.plan
        self.shapes = initial.shapes
        self.shapeOrder = initial.shapeOrder
        self.pickerOrder = initial.pickerOrder
        self.quietColors = initial.quietColors
        recomputePresence()
        navigator.releaseInput = { [weak self] id in _ = self?.screenFeed(id)?.control(false) }
        navigator.releaseChat = { [weak self] id in self?.closeChat(id) }
        backend.attach(sink: self)
        #if DEBUG
        if StressFeed.targetChatId != nil {
            StressFeed.start(on: self)
            return
        }
        if ProcessInfo.processInfo.arguments.contains("-PuppyOneNewChat") {
            Task {
                try? await Task.sleep(for: .seconds(3))
                self.navigator.showNewChat = true
            }
        }
        #endif
        backend.start()
    }

    // MARK: Derived

    func shape(_ key: String) -> ShapeInfo? {
        shapes[key]
    }

    var askForNotifications: Bool {
        backend.account.shouldRequestNotifications(account: account, loadState: loadState)
    }

    var islandChat: ChatModel? {
        guard case .chat(let id)? = navigator.path.last,
              let ch = directory.chat(id),
              let c = directory.computer(ch.c),
              c.isCloud,
              c.status != .creating else {
            return nil
        }
        return ch
    }

    func recomputePresence() {
        directory.recomputePresence { [weak self] chatId in
            self?.canDecide(chatId) ?? false
        }
    }

    // MARK: Chats

    func openChat(_ id: String) {
        retiring.remove(id)
        guard open[id] == nil, let ch = directory.chat(id) else { return }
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
        if let live = open[id] {
            chatCoalescer.cancel(id)
            reads.dropPending(id)
            snapshotGate.invalidate(for: id)
            live.leave()
            open[id] = nil
        }
        directory.chat(id)?.error = nil
        openChat(id)
    }

    func closeChat(_ id: String) {
        // A fresh remote handle initially publishes empty history, resetting the reader on every tab switch.
        guard let live = open[id], !navigator.isSuspendedChat(id) else { return }
        let st = directory.chat(id)?.st
        guard st != .working && st != .approval else {
            retiring.insert(id)
            return
        }
        retiring.remove(id)
        chatCoalescer.cancel(id)
        reads.dropPending(id)
        snapshotGate.invalidate(for: id)
        live.leave()
        open[id] = nil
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
        guard let live = open[id] ?? backend.chats.existingChatHandle(id) else { return }
        let gen = snapshotGate.begin(for: id)
        let snap = await live.snapshot()
        applySnapshot(snap, for: id, generation: gen)
    }

    func applySnapshot(_ snap: ChatSnapshot, for id: String, generation: UInt64) {
        guard snapshotGate.isCurrent(generation, for: id), let ch = directory.chat(id) else {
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
                Notifications.notifyDone(ch, enabled: preferences.notifyFinish && !pushReady)
                if syncsRemoteHistory { backend.directory.loadSessions(computerId: ch.c) }
            }
            if ch.st == .approval && (was != .approval || before.requestId != ch.approvalId) {
                Notifications.notifyNeedsYou(ch, enabled: preferences.notifyNeedsMe && !pushReady)
            }
            if ch.st == .done && retiring.contains(id) { closeChat(id) }
            if before != ch.activityDigest {
                recomputePresence()
                LiveActivities.sync(self)
            }
        }
    }

    @discardableResult
    func newChat(
        on cid: String,
        folder: String?,
        agent: AgentKind,
        model: String?,
        effort: String? = nil,
        mode: String? = nil,
        workspaceFiles: [String] = [],
        text: String
    ) -> String {
        let id = backend.chats.makeNewChatId()
        let ch = ChatModel(
            id: id,
            c: cid,
            f: folder,
            a: agent.rawValue,
            model: model,
            effort: effort,
            t: text.isEmpty ? "New chat" : String(text.prefix(28)),
            tm: "Now",
            st: .draft,
            turns: [],
            computerName: directory.computer(cid)?.name
        )
        ch.hostMode = mode
        directory.insertChatAtTop(ch)
        recomputePresence()
        if !text.isEmpty && !send(id, text: text, attachments: workspaceFiles) { discardUnsentChat(id) }
        return id
    }

    /// True means accepted locally, not delivered to the Host.
    @discardableResult
    func send(_ chatId: String, text: String, attachments: [String] = []) -> Bool {
        guard signedIn, !signingOut, let ch = directory.chat(chatId), !ch.teammate,
              let computer = directory.computer(ch.c), computer.canSend(in: ch.f) else { return false }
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

    func stop(_ chatId: String) {
        (open[chatId] ?? backend.chats.existingChatHandle(chatId))?.stop()
        refreshChat(chatId)
    }

    func canDecide(_ chatId: String) -> Bool {
        directory.chat(chatId).map {
            backend.chats.canDecideApproval(chat: $0, isOpen: open[chatId] != nil)
        } ?? false
    }

    func decide(_ chatId: String, _ d: Decision, requestId: String? = nil) {
        guard let live = open[chatId] ?? backend.chats.existingChatHandle(chatId),
              let req = directory.chat(chatId)?.approvalId,
              requestId == req || (requestId == nil && !syncsRemoteHistory) else {
            return
        }
        live.approve(requestId: req, decision: d)
        refreshChat(chatId)
    }

    func renameChat(_ id: String, to name: String) {
        guard capabilities.chatEdits, let ch = directory.chat(id), !name.isEmpty else { return }
        ch.t = name
        backend.chatEditing?.renameChat(id, to: name)
        recomputePresence()
    }

    func deleteChat(_ id: String) {
        guard capabilities.chatEdits else { return }
        backend.chatEditing?.deleteChat(id)
        directory.removeChats { $0.id == id }
        navigator.removeChatRoutes(id)
        recomputePresence()
        LiveActivities.sync(self)
    }

    func setAgent(_ id: String, _ agent: AgentKind, model: String?, effort: String? = nil) {
        guard let ch = directory.chat(id) else { return }
        if syncsRemoteHistory {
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

    // MARK: BackendSink

    func backendDidUpdateAccount(_ a: AccountInfo, signedIn nextSignedIn: Bool) {
        let wasIn = signedIn
        account = a
        signedIn = nextSignedIn
        if let email = a.email {
            let local = email.split(separator: "@").first.map(String.init) ?? email
            user = UserInfo(name: local.prefix(1).uppercased() + local.dropFirst(), email: email)
        }
        if signedIn && !wasIn { Task { await registerPush() } }
        guard !signedIn && wasIn && a.state != .restoring else { return }
        resetPush()
        chatCoalescer.cancelAll()
        reads.dropAllPending()
        snapshotGate.invalidateAll()
        open.values.forEach { $0.leave() }
        open = [:]
        retiring.removeAll()
        screens.values.forEach { $0.close() }
        screens = [:]
        navigator.reset()
        preferences.lastComputer = nil
        directory.reset()
        LiveActivities.sync(self)
        user = UserInfo(name: "", email: "")
        filesState = [:]
        computerAgents = [:]
        copiedDeviceCode = nil
    }

    func backendDidOpenSignInURL(_ url: URL?) {
        signInURL = url
    }

    func backendDidUpdateComputers(_ next: [Computer], spaces: [SpaceInfo], loadState: LoadState) {
        self.loadState = loadState
        reconcilePlaces(next)
        directory.updateComputers(next, spaces: spaces) { [weak self] id in
            self?.canDecide(id) ?? false
        }
        restorePlace()
    }

    func backendDidUpdateSessions(computerId cid: String, sessions rows: [SessionInfo]) {
        guard signedIn, directory.computer(cid) != nil else { return }
        directory.mergeSessions(
            computerId: cid,
            rows: rows,
            openIds: Set(open.keys)
        ) { [weak self] id in
            self?.canDecide(id) ?? false
        }
    }

    func backendDidUpdateFilesState(computerId cid: String, state: FilesState) {
        filesState[cid] = state
    }

    func backendDidChangeChat(_ chatId: String, immediate: Bool) {
        if immediate { refreshChat(chatId) }
        else { chatCoalescer.schedule(chatId) }
    }

    func backendDidUpdateAgents(computerId cid: String, info: ComputerAgentsInfo, copiedCode: String?) {
        if let copiedCode { copiedDeviceCode = copiedCode }
        computerAgents[cid] = info
    }
}
