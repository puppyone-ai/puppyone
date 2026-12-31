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
    @ObservationIgnored let deviceAccess: DeviceAccess?

    @ObservationIgnored private(set) var workspaces: [String: ComputerWorkspace] = [:]
    @ObservationIgnored private var login: String?
    @ObservationIgnored var pushToken: String?
    @ObservationIgnored var pushRevision = 0
    @ObservationIgnored var pushReady = false
    @ObservationIgnored var signingOut = false

    var capabilities: Capabilities { Capabilities(backend) }
    private(set) var account: AccountInfo?
    var signInURL: URL?
    var loadState: LoadState
    var startError: String?
    private(set) var signedIn: Bool
    var user: UserInfo
    var plan: PlanInfo?
    var shapes: [String: ShapeInfo]
    var shapeOrder: [String]
    var quietColors: [String]

    @ObservationIgnored let fileRegistry = FileRegistry()
    var computerAgents: [String: ComputerAgentsInfo] = [:]

    init(backend: any Backend, preferences: Preferences? = nil) {
        self.backend = backend
        self.deviceAccess = (backend as? any AccessDirectory).map { service in
            DeviceAccess { try await service.accessDevices() }
        }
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
        // Only local previews start signed in without a broker binding.
        self.login = initial.signedIn ? initial.account?.login ?? "preview" : nil
        self.account = initial.account
        self.user = initial.user
        self.plan = initial.plan
        self.shapes = initial.shapes
        self.shapeOrder = initial.shapeOrder
        self.quietColors = initial.quietColors
        // Record initial admissions without pruning drafts from an incomplete snapshot.
        reconcileFileAccess(initial.computers, loadState: .loading)
        recomputePresence()
        navigator.didNavigate = { [weak self] in self?.navigationChanged() }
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
        signedIn && !signingOut && backend.account.shouldRequestNotifications(account: account, loadState: loadState)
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

    // MARK: Computer workspaces

    func workspace(_ cid: String) -> ComputerWorkspace {
        if let existing = workspaces[cid] { return existing }
        let chats = WorkspaceChats(cid: cid, backend: backend, directory: directory, preferences: preferences,
                                   pushReady: { [weak self] in self?.pushReady == true }) { [weak self] in
            guard let self else { return }
            self.recomputePresence()
            LiveActivities.sync(self)
        }
        let next = ComputerWorkspace(chats: chats, files: WorkspaceFiles(cid: cid, backend: backend, directory: directory))
        workspaces[cid] = next
        return next
    }

    func removeWorkspace(_ cid: String) {
        workspaces.removeValue(forKey: cid)?.stopReaders()
    }

    func chats(for id: String) -> WorkspaceChats? {
        directory.chat(id).map { workspace($0.c).chats }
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
        guard signedIn, !signingOut, let computer = directory.computer(cid),
              let admission = computer.chatAdmission(in: folder) else { return id }
        let ch = ChatModel(
            id: id,
            c: cid,
            admission: admission,
            f: folder,
            a: agent.rawValue,
            model: model,
            effort: effort,
            t: text.isEmpty ? "New chat" : String(text.prefix(28)),
            tm: "Now",
            st: .draft,
            turns: [],
            computerName: computer.name
        )
        ch.serverMode = mode
        directory.insertChatAtTop(ch)
        recomputePresence()
        if !text.isEmpty && !send(id, text: text, attachments: workspaceFiles) { discardUnsentChat(id) }
        return id
    }

    /// True means accepted locally, not delivered to the Host.
    @discardableResult
    func send(_ chatId: String, text: String, attachments: [String] = []) -> Bool {
        guard signedIn, !signingOut, let ch = directory.chat(chatId), !ch.readOnly,
              let computer = directory.computer(ch.c), computer.chatAdmission(in: ch.f) == ch.admission,
              computer.canSend(in: ch.f) else { return false }
        return workspace(ch.c).chats.send(ch, text: text, attachments: attachments)
    }

    func canDecide(_ chatId: String) -> Bool {
        directory.chat(chatId).map {
            backend.chats.canDecideApproval(chat: $0, isOpen: workspaces[$0.c]?.chats.open[chatId] != nil)
        } ?? false
    }

    func decide(_ chatId: String, _ d: Decision, requestId: String? = nil) {
        chats(for: chatId)?.decide(chatId, d, requestId: requestId)
    }

    func renameChat(_ id: String, to name: String) {
        guard capabilities.chatEdits, let ch = directory.chat(id), !name.isEmpty else { return }
        ch.t = name
        backend.chatEditing?.renameChat(id, to: name)
        recomputePresence()
    }

    func deleteChat(_ id: String) {
        guard capabilities.chatEdits else { return }
        chats(for: id)?.invalidate(id)
        backend.chatEditing?.deleteChat(id)
        directory.removeChats { $0.id == id }
        navigator.removeChatRoutes(id)
        recomputePresence()
        LiveActivities.sync(self)
    }

    // MARK: BackendSink

    func backendDidUpdateAccount(_ a: AccountInfo) {
        let next = accountTransition(previous: login, account: a)
        let wasIn = signedIn
        login = next.login
        account = a
        if next.reset {
            signedIn = false
            clearAccount()
        } else if wasIn && !next.signedIn && !signingOut {
            pauseAccount()
        }
        signedIn = next.signedIn
        guard signedIn, !signingOut else { return }
        if let email = a.email {
            let local = email.split(separator: "@").first.map(String.init) ?? email
            user = UserInfo(name: local.prefix(1).uppercased() + local.dropFirst(), email: email)
        }
        if !wasIn || next.reset {
            workspaces.values.forEach { $0.chats.resume() }
            navigationChanged()
            let expected = login
            Task {
                guard login == expected else { return }
                await registerPush()
            }
        }
    }

    private func clearAccount() {
        loadState = .idle
        plan = nil
        signInURL = nil
        deviceAccess?.reset()
        fileRegistry.clear()
        resetPush()
        workspaces.values.forEach { $0.stopReaders() }
        workspaces.removeAll()
        navigator.reset()
        preferences.lastComputer = nil
        directory.reset()
        LiveActivities.sync(self)
        user = UserInfo(name: "", email: "")
        computerAgents = [:]
    }

    func backendDidOpenSignInURL(_ url: URL?) {
        signInURL = url
    }

    func backendDidUpdateComputers(_ next: [Computer], spaces: [SpaceInfo], loadState: LoadState) {
        self.loadState = loadState
        reconcileFileAccess(next, loadState: loadState)
        reconcilePlaces(next)
        directory.updateComputers(next, spaces: spaces) { [weak self] id in
            self?.canDecide(id) ?? false
        }
        restorePlace()
    }

    func backendDidUpdateSessions(computerId cid: String, sessions rows: [SessionInfo],
                                  status: DirectoryStatus = .complete) {
        guard let computer = directory.computer(cid), computer.isCloud else { return }
        applyDirectory(on: computer, rows: rows, status: status)
    }

    func applyDirectory(on computer: Computer, rows: [SessionInfo], status: DirectoryStatus,
                        folder: String? = nil, projects: [PersonalChatProject] = [], primaryCount: Int? = nil) {
        let cid = computer.id
        guard signedIn, !signingOut, let current = directory.computer(cid),
              current.target == computer.target, let admission = computer.chatAdmission(in: folder),
              current.chatAdmission(in: folder) == admission else { return }
        let previous = directory.chats(on: cid).map(\.id)
        directory.setChats(ChatModel.mergeSessions(
            computerId: cid, rows: rows, existing: directory.allChats, byId: directory.chatsById,
            openIds: workspaces[cid]?.chats.openIDs ?? [], computerName: current.name,
            admission: admission, folder: folder, status: status,
            projects: projects, primaryCount: primaryCount
        ))
        for id in previous where directory.chat(id) == nil {
            workspaces[cid]?.chats.invalidate(id)
            navigator.removeChatRoutes(id)
        }
        directory.syncedAt = .now
        recomputePresence()
    }

    func backendDidUpdateFilesState(computerId cid: String, state: FilesState) {
        guard signedIn, directory.computer(cid) != nil else { return }
        workspace(cid).files.state = state
    }

    func backendDidChangeChat(_ chatId: String, immediate: Bool) {
        chats(for: chatId)?.changed(chatId, immediate: immediate)
    }

    func backendDidUpdateAgents(_ info: ComputerAgentsInfo) {
        guard signedIn, !signingOut, directory.computer(info.target.id)?.target == info.target else { return }
        computerAgents[info.target.id] = info
    }
}
