import Foundation
import Observation

/// The app's observable state and action router, backed by a pluggable `Backend`.
@MainActor @Observable
final class AppStore: BackendSink {
    static func live() -> AppStore { AppStore(backend: CoreBackend()) }
    static func sample() -> AppStore { AppStore(backend: SampleBackend()) }
    #if DEBUG
    static func byoDemo(mode: String) -> AppStore { AppStore(backend: CoreBackend.byoDemo(mode: mode)) }
    #endif

    @ObservationIgnored let backend: any Backend
    @ObservationIgnored var open: [String: any ChatHandle] = [:]
    @ObservationIgnored var snapshotGate = SnapshotGate()
    @ObservationIgnored lazy var chatCoalescer = Coalescer<String>(window: .milliseconds(50)) { [weak self] id in
        self?.refreshChat(id)
    }

    var capabilities: Capabilities { backend.capabilities }
    var account: AccountInfo?
    var signInURL: URL?
    var loadState: LoadState
    var spaces: [SpaceInfo] = []
    var startError: String?
    var signedIn: Bool
    var user: UserInfo
    var plan: PlanInfo?
    var shapes: [String: ShapeInfo]
    var shapeOrder: [String]
    var quietColors: [String]

    var computers: [Computer]
    var chatsById: [String: ChatModel] = [:]
    var chatOrder: [String] = []
    var presence: [String: Presence] = [:]
    var filesState: [String: FilesState] = [:]
    var screens: [String: ScreenFeed] = [:]
    var computerAgents: [String: ComputerAgentsInfo] = [:]
    var copiedDeviceCode: String?

    var path: [Route] = []
    var showNewChat = false; var newChatPlace: Place?; var newChatText = ""
    var folded: Set<String>
    var appearance: Appearance = .system
    var notifyFinish = true; var notifyNeedsMe = true; var notifySleepWake = false
    var askBeforeCommands = true
    var tookOver: Set<String> = []; var islandExpanded = false
    var computerTab: [String: ComputerTab] = [:]

    init(backend: any Backend) {
        self.backend = backend
        let initial = backend.initialState
        self.startError = initial.startError
        self.loadState = initial.loadState
        self.signedIn = initial.signedIn
        self.account = initial.account
        self.user = initial.user
        self.plan = initial.plan
        self.shapes = initial.shapes
        self.shapeOrder = initial.shapeOrder
        self.quietColors = initial.quietColors
        self.computers = initial.computers
        self.folded = initial.foldedComputers
        setChats(initial.chats)
        recomputePresence()
        backend.attach(sink: self)
        #if DEBUG
        if StressFeed.targetChatId != nil {
            StressFeed.start(on: self)
            return
        }
        if ProcessInfo.processInfo.arguments.contains("-PuppyOneNewChat") {
            Task { try? await Task.sleep(for: .seconds(3)); self.showNewChat = true }
        }
        #endif
        backend.start()
    }

    // MARK: Lookups

    func computer(_ id: String) -> Computer? { computers.first { $0.id == id } }
    func chat(_ id: String) -> ChatModel? { chatsById[id] }
    var allChats: [ChatModel] { chatOrder.compactMap { chatsById[$0] } }
    func chats(on cid: String) -> [ChatModel] { chatOrder.compactMap { chatsById[$0] }.filter { $0.c == cid } }
    func isBusy(_ cid: String) -> Bool { presence[cid]?.hasWorking == true }
    func shape(_ key: String) -> ShapeInfo? { shapes[key] }
    var askForNotifications: Bool { backend.account.shouldRequestNotifications(account: account, loadState: loadState) }

    var islandChat: ChatModel? {
        guard case .chat(let id)? = path.last, let ch = chat(id), let c = computer(ch.c), c.isCloud, c.status != .creating else { return nil }
        return ch
    }

    func setChats(_ list: [ChatModel]) {
        if !ChatModel.matchesByIdentity(chatsById, list) { chatsById = Dictionary(uniqueKeysWithValues: list.map { ($0.id, $0) }) }
        let nextOrder = list.map(\.id)
        if nextOrder != chatOrder { chatOrder = nextOrder }
    }
    func insertChatAtTop(_ ch: ChatModel) {
        chatsById[ch.id] = ch; chatOrder.removeAll { $0 == ch.id }; chatOrder.insert(ch.id, at: 0)
    }
    func removeChats(where shouldRemove: (ChatModel) -> Bool) {
        let removedIds = Set(chatsById.values.filter(shouldRemove).map(\.id))
        guard !removedIds.isEmpty else { return }
        for id in removedIds { chatsById[id] = nil }
        chatOrder.removeAll { removedIds.contains($0) }
    }

    // MARK: Chats

    func openChat(_ id: String) {
        guard open[id] == nil, let ch = chat(id) else { return }
        do {
            open[id] = try backend.chats.openChat(chat: ch) { [weak self] in self?.chatCoalescer.schedule(id) }
            refreshChat(id)
        } catch {
            ch.error = error.localizedDescription
        }
    }

    func closeChat(_ id: String) {
        guard let live = open[id] else { return }
        let st = chat(id)?.st
        guard st != .working && st != .approval else { return }
        chatCoalescer.cancel(id)
        snapshotGate.invalidate(for: id)
        live.leave()
        open[id] = nil
    }

    func refreshChat(_ id: String) {
        Task { [weak self] in await self?.refreshChatAsync(id) }
    }

    func refreshChatAsync(_ id: String) async {
        guard let live = open[id] ?? backend.chats.existingChatHandle(id) else { return }
        let gen = snapshotGate.begin(for: id)
        let snap = await live.snapshot()
        applySnapshot(snap, for: id, generation: gen)
    }

    func applySnapshot(_ snap: ChatSnapshot, for id: String, generation: UInt64) {
        guard snapshotGate.isCurrent(generation, for: id), let ch = chat(id) else { return }
        ChatSignpost.measureMainRefresh {
            let before = ch.activityDigest
            let was = ch.st
            let compName = computer(ch.c)?.name
            ChatSignpost.measureChatApply { ch.apply(snap, computerName: compName) }
            if was == .working && ch.st == .done { Notifications.notifyDone(ch, enabled: notifyFinish) }
            if was != .approval && ch.st == .approval { Notifications.notifyNeedsYou(ch, enabled: notifyNeedsMe) }
            if before != ch.activityDigest { recomputePresence(); LiveActivities.sync(self) }
        }
    }

    @discardableResult
    func newChat(on cid: String, folder: String?, agent: AgentKind, model: String?, effort: String? = nil, text: String) -> String {
        let id = backend.chats.makeNewChatId()
        let ch = ChatModel(id: id, c: cid, f: folder, a: agent.rawValue, model: model, effort: effort,
                           t: text.isEmpty ? "New chat" : String(text.prefix(28)), tm: "Now", st: .draft,
                           turns: [], computerName: computer(cid)?.name)
        insertChatAtTop(ch)
        recomputePresence()
        if !text.isEmpty { send(id, text: text) }
        return id
    }

    func send(_ chatId: String, text: String, attachments: [String] = []) {
        if let ch = chat(chatId) {
            if ch.turns.isEmpty || ch.t == "New chat" { ch.t = String(text.prefix(40)) }
            ch.updated = .now; ch.tm = Chat.compactTime(.now)
        }
        openChat(chatId)
        guard let live = open[chatId] ?? backend.chats.existingChatHandle(chatId) else { return }
        do { try live.send(text: text, attachments: attachments) } catch { chat(chatId)?.error = error.localizedDescription }
        refreshChat(chatId)
    }

    func stop(_ chatId: String) { (open[chatId] ?? backend.chats.existingChatHandle(chatId))?.stop(); refreshChat(chatId) }
    func canDecide(_ chatId: String) -> Bool { chat(chatId).map { backend.chats.canDecideApproval(chat: $0, isOpen: open[chatId] != nil) } ?? false }
    func decide(_ chatId: String, _ d: Decision) {
        guard let live = open[chatId] ?? backend.chats.existingChatHandle(chatId),
              let req = chat(chatId)?.approvalId else { return }
        live.approve(requestId: req, decision: d)
        refreshChat(chatId)
    }

    func startNewChat(_ cid: String, folder: String?, text: String = "") {
        newChatPlace = Place(cid: cid, folder: folder); newChatText = text; showNewChat = true
    }

    func renameChat(_ id: String, to name: String) {
        guard capabilities.chatEdits, let ch = chat(id), !name.isEmpty else { return }
        ch.t = name; backend.admin?.renameChat(id, to: name); recomputePresence()
    }

    func deleteChat(_ id: String) {
        guard capabilities.chatEdits else { return }
        backend.admin?.deleteChat(id); removeChats { $0.id == id }; path.removeAll { $0 == .chat(id) }
        recomputePresence(); LiveActivities.sync(self)
    }

    func setAgent(_ id: String, _ agent: AgentKind, model: String?, effort: String? = nil) {
        guard let ch = chat(id) else { return }
        ch.a = agent.rawValue; ch.model = model; ch.effort = effort
        ch.recomputePreview(computerName: computer(ch.c)?.name)
        backend.agents?.selectPersonalAgent(computerId: ch.c, cliId: agent == .puppy ? nil : agent.rawValue, model: model, effort: effort)
    }

    // MARK: Actions

    func reload() { backend.directory.refresh(); for c in computers { backend.directory.loadSessions(computerId: c.id) } }
    func cancelSignIn() { signInURL = nil; backend.account.cancelSignIn() }
    func openFiles(_ cid: String, again: Bool = false) {
        if let files = backend.files { filesState[cid] = files.openFiles(computerId: cid, again: again) }
    }
    func agents(on cid: String?) -> [AgentKind] { backend.chats.availableAgents(on: cid, cached: cid.flatMap { agentsInfo(for: $0) }) }
    func agentsInfo(for cid: String) -> ComputerAgentsInfo? {
        computerAgents[cid] ?? backend.agents?.agentsInfo(computerId: cid, computerName: computer(cid)?.name ?? "Cloud Computer")
    }

    func deleteComputer(_ cid: String) {
        backend.admin?.deleteComputer(computerId: cid)
        path.removeAll { $0.computerId == cid }
    }

    // MARK: BackendSink

    func backendDidUpdateAccount(_ a: AccountInfo, signedIn nextSignedIn: Bool) {
        let wasIn = signedIn; account = a; signedIn = nextSignedIn
        if let email = a.email {
            let local = email.split(separator: "@").first.map(String.init) ?? email
            user = UserInfo(name: local.prefix(1).uppercased() + local.dropFirst(), email: email)
        }
        guard !signedIn && wasIn && a.state != .restoring else { return }
        chatCoalescer.cancelAll()
        snapshotGate.invalidateAll()
        open.values.forEach { $0.leave() }; open = [:]
        screens.values.forEach { $0.close() }; screens = [:]
        path = []; computers = []; chatsById = [:]; chatOrder = []; spaces = []
        filesState = [:]; computerAgents = [:]; presence = [:]; copiedDeviceCode = nil
    }

    func backendDidOpenSignInURL(_ url: URL?) { signInURL = url }

    func backendDidUpdateComputers(_ next: [Computer], spaces: [SpaceInfo], loadState: LoadState) {
        self.loadState = loadState; self.spaces = spaces; computers = next
        let ids = Set(next.map(\.id)); removeChats { !ids.contains($0.c) }; recomputePresence()
    }

    func backendDidUpdateSessions(computerId cid: String, sessions rows: [SessionInfo]) {
        let merged = ChatModel.mergeSessions(
            computerId: cid, rows: rows, existing: allChats, byId: chatsById,
            openIds: Set(open.keys), computerName: computer(cid)?.name
        )
        setChats(merged); recomputePresence()
    }

    func backendDidUpdateFilesState(computerId cid: String, state: FilesState) { filesState[cid] = state }
    func backendDidChangeChat(_ chatId: String, immediate: Bool) { if immediate { refreshChat(chatId) } else { chatCoalescer.schedule(chatId) } }
    func backendDidUpdateAgents(computerId cid: String, info: ComputerAgentsInfo, copiedCode: String?) {
        if let copiedCode { copiedDeviceCode = copiedCode }
        computerAgents[cid] = info
    }
}
