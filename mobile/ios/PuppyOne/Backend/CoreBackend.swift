import Foundation
import os

/// The shared Rust core (`mobile/bridge`, po-mobile): the same account, computers and Agent sessions as desktop.
enum Core {
    /// The endpoints desktop ships (`desktop-cloud.json`, copied in by `mobile/tools/build_bridge_ios.sh`).
    static func start(_ events: MobileEvents) -> Mobile? {
        guard let url = Bundle.main.url(forResource: "desktop-cloud", withExtension: "json"),
              let config = try? String(contentsOf: url, encoding: .utf8) else { return nil }
        return try? Mobile(cloudConfig: config, dataDir: nil, proxy: nil, events: events)
    }
}

private final class CoreEvents: MobileEvents, Sendable {
    private let handler = OSAllocatedUnfairLock<(@MainActor @Sendable (Change) -> Void)?>(initialState: nil)

    func bind(_ onChange: @escaping @MainActor @Sendable (Change) -> Void) {
        handler.withLock { $0 = onChange }
    }

    func changed(change: Change) {
        guard let onChange = handler.withLock({ $0 }) else { return }
        Task { @MainActor in onChange(change) }
    }
}

private final class CoreAgentsListener: AgentsEvents, Sendable {
    private let onChanged: @MainActor @Sendable (String) -> Void

    init(onChanged: @escaping @MainActor @Sendable (String) -> Void) {
        self.onChanged = onChanged
    }

    func changed(computerId: String) {
        let onChanged = self.onChanged
        Task { @MainActor in onChanged(computerId) }
    }
}

/// Live backend backed by UniFFI `po-mobile` (`Mobile` + `MobileAgents`).
@MainActor
final class CoreBackend: Backend, AccountService, ComputerDirectory, ChatService, FileBrowser, ScreenService, CloudAgentService,
                         ComputerProvisioning, PushRegistration {
    let initialState: BackendInitialState
    let syncsRemoteHistory = true
    /// `LiveChat.send` takes text only.
    let acceptsAttachments = false

    var account: any AccountService { self }
    var directory: any ComputerDirectory { self }
    var chats: any ChatService { self }
    var files: (any FileBrowser)? { self }
    var screen: (any ScreenService)? { self }
    var agents: (any CloudAgentService)? { self }
    var admin: (any ComputerAdmin)? { nil }
    var provisioning: (any ComputerProvisioning)? { core == nil ? nil : self }
    var chatEditing: (any ChatEditing)? { nil }
    var terminal: (any TerminalService)? { nil }
    var localContent: (any LocalContent)? { nil }

    let core: Mobile?
    let personal = PersonalDirectory()
    private var attachedLogin: String?
    private var cloudAgentsClient: MobileAgents?
    private var computerNames: [String: String] = [:]
    private weak var sink: (any BackendSink)?
    private(set) var targets: [String: MachineTarget] = [:]

    func target(for id: String) throws -> MachineTarget {
        guard let target = targets[id] else { throw MobileError.Failed(reason: String(localized: "Not available on this computer.")) }
        return target
    }
    private let demoComputerId: String?

    init() {
        let catalog = ShapeCatalog.load()
        demoComputerId = nil

        let events = CoreEvents()
        let mobile = Core.start(events)
        core = mobile
        initialState = BackendInitialState(
            startError: mobile == nil ? String(localized: "This build has no account service.") : nil,
            loadState: .idle,
            signedIn: false,
            account: mobile?.account(),
            user: UserInfo(name: "", email: ""),
            plan: nil,
            computers: [],
            chats: [],
            foldedComputers: [],
            shapes: catalog.shapes,
            shapeOrder: catalog.shapeOrder,
            quietColors: catalog.quietColors
        )
        events.bind { [weak self] change in
            self?.handle(change)
        }
    }

    #if DEBUG
    private init(byoDemoMode: String) {
        let catalog = ShapeCatalog.load()
        core = nil
        let cid = ByoDemoLaunch.computerId
        let target = MachineTarget(id: cid, kind: .cloud, admission: cid)
        demoComputerId = cid
        let demoComp = Computer(
            id: cid,
            name: "Studio (Demo)",
            shape: "monitor",
            color: "#5D7D9C",
            kind: "cloud",
            status: .running,
            size: "4 vCPU · 8 GB",
            region: "us-west",
            hw: nil,
            seen: nil,
            folders: ["puppyone", "docs"],
            target: target
        )
        initialState = BackendInitialState(
            startError: nil,
            loadState: .ready,
            signedIn: true,
            account: nil,
            user: UserInfo(name: "Demo", email: "demo@puppyone.local"),
            plan: nil,
            computers: [demoComp],
            chats: [],
            foldedComputers: [],
            shapes: catalog.shapes,
            shapeOrder: catalog.shapeOrder,
            quietColors: catalog.quietColors
        )
        targets[cid] = target
        computerNames[cid] = demoComp.name
        cloudAgentsClient = debugDemoAgents(
            mode: byoDemoMode,
            computerId: cid,
            events: CoreAgentsListener { [weak self] cid in
                self?.notifyAgentsChanged(cid)
            }
        )
    }

    static func byoDemo(mode: String) -> CoreBackend { CoreBackend(byoDemoMode: mode) }
    #endif

    func attach(sink: any BackendSink) { self.sink = sink }

    func start() {
        if let cid = demoComputerId {
            notifyAgentsChanged(cid)
            return
        }
        // Restore may have completed before CoreEvents.bind or sink attachment.
        handle(.account)
        #if DEBUG
        if ProcessInfo.processInfo.arguments.contains("-PuppyOneSignIn") {
            Task {
                try? await Task.sleep(for: .seconds(2))
                self.signIn()
            }
        }
        #endif
    }

    func shouldRequestNotifications(account: AccountInfo?, loadState: LoadState) -> Bool {
        account?.state == .signedIn && loadState == .ready
    }

    // MARK: Core events

    func handle(_ change: Change) {
        guard let core, sink != nil else { return }
        switch change {
        case .account:
            let account = core.account()
            let changed = attachedLogin != account.login
            if changed {
                disconnectAgents()
                personal.reset()
                targets.removeAll()
                computerNames.removeAll()
                attachedLogin = account.login
                if let login = attachedLogin {
                    cloudAgentsClient = core.agents(events: CoreAgentsListener { [weak self] cid in
                        guard let self, self.attachedLogin == login else { return }
                        self.notifyAgentsChanged(cid)
                    })
                }
            }
            sink?.backendDidUpdateAccount(account)
            // The directory notification may have arrived before account restoration.
            if changed, attachedLogin != nil { handle(.computers) }

        case .openUrl(let url):
            guard core.account().state == .signingIn else { return }
            sink?.backendDidOpenSignInURL(URL(string: url))
        case .closeBrowser:
            guard core.account().state != .signingIn else { return }
            sink?.backendDidOpenSignInURL(nil)
        case .computers:
            guard let login = attachedLogin else { return }
            let loadState = core.loadState()
            let spaces = core.spaces()
            let snapshot = core.machineSnapshot()
            guard login == core.account().login else { return }
            personal.apply(snapshot)
            (sink as? MachineDirectorySink)?.didReadMachines(loaded: snapshot.personalLoaded, issue: snapshot.personalIssue)
            let next = snapshot.cloud.map(Computer.init)
            computerNames = Dictionary(uniqueKeysWithValues: next.map { ($0.id, $0.name) })
            let cloud = snapshot.cloud.map(\.target)
            let newlyAdded = cloud.filter { targets[$0.id] != $0 }
            targets = Dictionary(uniqueKeysWithValues: (cloud + snapshot.personal.map(\.target)).map { ($0.id, $0) })
            sink?.backendDidUpdateComputers(next + personal.computers, spaces: spaces, loadState: loadState)
            for target in newlyAdded { core.loadSessions(target: target) }
        case .sessionLoading(let cid):
            guard targets[cid] != nil else { return }
            (sink as? MachineDirectorySink)?.didChangeSessionLoading(cid, loading: core.sessionsLoading(computerId: cid))
        case .sessions(let cid):
            guard let target = targets[cid], let page = core.sessionPage(target: target) else { return }
            sink?.backendDidUpdateSessions(computerId: cid, sessions: page.rows, status: page.status)
        case .files(let cid):
            guard let target = targets[cid], target.kind == .cloud else { return }
            sink?.backendDidUpdateFilesState(computerId: cid, state: core.filesState(target: target))
        }
    }

    func notifyAgentsChanged(_ cid: String) {
        guard let target = targets[cid],
              let info = agentsInfo(target: target, computerName: computerNames[cid] ?? "Cloud Computer") else { return }
        sink?.backendDidUpdateAgents(info)
    }

    // MARK: AccountService

    func signIn() { core?.signIn() }
    func signOut() { core?.signOut() }
    func cancelSignIn() { core?.cancelSignIn() }

    // MARK: ComputerDirectory

    func refresh() { core?.refresh() }
    func refreshPersonal() { core?.refreshPersonal() }

    func loadSessions(computerId: String) {
        if let target = targets[computerId], target.kind == .cloud { core?.loadSessions(target: target) }
    }

    // MARK: ChatService

    func makeNewChatId() -> String { UUID().uuidString }
    func shouldAutoFocusEmptyChat(_ chat: ChatModel) -> Bool { chat.turns.isEmpty && chat.sessionId == nil }
    func canDecideApproval(chat: ChatModel, isOpen: Bool) -> Bool { isOpen && chat.approvalId != nil }
    func existingChatHandle(_ chatId: String) -> (any ChatHandle)? { nil }

    func openChat(chat: ChatModel, onChange: @escaping @MainActor @Sendable () -> Void) throws -> any ChatHandle {
        guard let core else { throw MobileError.Configuration }
        let target = try target(for: chat.c)
        let session = chat.sessionId
        if target.kind == .device {
            let grant = try personal.agentFolder(target, chat.f, admission: chat.admission)
            let choice = ServerAgentChoice(provider: chat.a, model: chat.model, effort: chat.effort, mode: chat.serverMode)
            return try CoreChatHandle(live: grant.openChat(sessionId: session, choice: choice, events: ChatListener(onChange: onChange)))
        }
        guard target.admission == chat.admission else { throw MobileError.Failed(reason: String(localized: "Not available on this computer.")) }
        let cliId = chat.a == AgentKind.puppy.rawValue ? nil : chat.a
        let live = try core.openChat(
            target: target,
            sessionId: session,
            cliId: cliId,
            model: chat.model,
            effort: chat.effort,
            events: ChatListener(onChange: onChange)
        )
        return CoreChatHandle(live: live)
    }

    func availableAgents(on computerId: String?, cached: ComputerAgentsInfo?) -> [AgentKind] {
        var list: [AgentKind] = [.puppy]
        if let info = cached, !info.unsupported {
            for cli in info.clis {
                let kind = AgentKind(agentId: cli.id)
                if !list.contains(kind) { list.append(kind) }
            }
        }
        return list
    }

    // MARK: FileBrowser

    func openFiles(target: MachineTarget, again: Bool) -> FilesState {
        guard targets[target.id] == target else { return .closed }
        if target.kind == .device { return .ready }
        guard let core else { return .closed }
        core.openFiles(target: target, again: again)
        return core.filesState(target: target)
    }

    // MARK: ComputerProvisioning

    /// The cloud picks a new computer's size and region.
    var choosesSizeAndRegion: Bool { false }

    var requiresOrganization: Bool { true }

    func createComputer(_ intent: CreationIntent) async throws -> String {
        guard let core else { throw MobileError.Configuration }
        let id = try await core.createCloudComputer(intent: intent)
        // The core already lists it; read that now so the page about to open finds it.
        handle(.computers)
        return id
    }

    func createProgress(computerId: String) -> Double? { nil }

    func listFiles(_ file: FileLocation) async throws -> [FileEntry] {
        let core = try client(for: file.target)
        if file.target.kind == .device { return try await personal.list(file) }
        return try await core.listFiles(target: file.target, path: file.relativePath)
    }

    func readFile(_ file: FileLocation) async throws -> FileContent {
        let core = try client(for: file.target)
        if file.target.kind == .device {
            return try await personal.folder(for: file).readFile(path: file.relativePath)
        }
        return try await core.readFile(target: file.target, path: file.relativePath)
    }

    func versions(target: MachineTarget, more: Bool) async throws -> VersionList {
        let core = try client(for: target)
        return try await core.versions(target: target, more: more)
    }

    func version(target: MachineTarget, versionId: String) async throws -> VersionInfo {
        let core = try client(for: target)
        return try await core.version(target: target, versionId: versionId)
    }

    // MARK: ScreenService

    func openScreen(target: MachineTarget, rgba: Bool, events: any ScreenEvents) throws -> LiveScreen? {
        try core?.openScreen(
            target: target, rgba: rgba, events: events, output: events as? any VideoOutput
        )
    }

    // MARK: CloudAgentService

    func disconnectAgents() {
        cloudAgentsClient?.leave()
        cloudAgentsClient = nil
    }

    private func agentClient(for target: MachineTarget) -> MobileAgents? {
        guard target.kind == .cloud, targets[target.id] == target else { return nil }
        return cloudAgentsClient
    }

    func agentsInfo(target: MachineTarget, computerName: String) -> ComputerAgentsInfo? {
        agentClient(for: target)?.computerInfo(target: target, computerName: computerName)
    }

    func probeAgents(target: MachineTarget) {
        guard let client = agentClient(for: target) else { return }
        guard client.probeStatus(target: target) else { return }
        notifyAgentsChanged(target.id)
    }

    @discardableResult
    func selectCloudAgent(target: MachineTarget, cliId: String?, model: String?, effort: String?) -> Bool {
        guard let client = agentClient(for: target),
              client.selectAgent(target: target, cliId: cliId, model: model, effort: effort) else { return false }
        notifyAgentsChanged(target.id)
        return true
    }

    func retryCli(target: MachineTarget, cliId: String) {
        guard let client = agentClient(for: target) else { return }
        guard client.retry(target: target, cliId: cliId) else { return }
        notifyAgentsChanged(target.id)
    }
}
