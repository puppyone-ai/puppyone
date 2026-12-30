import Foundation
import os
import UIKit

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
    private let onChanged: @MainActor @Sendable (String, String?) -> Void
    private let openUrls: Bool

    init(
        openUrls: Bool = true,
        onChanged: @escaping @MainActor @Sendable (String, String?) -> Void
    ) {
        self.openUrls = openUrls
        self.onChanged = onChanged
    }

    func changed(computerId: String) {
        let onChanged = self.onChanged
        Task { @MainActor in onChanged(computerId, nil) }
    }

    func copyCode(computerId: String, code: String) {
        let onChanged = self.onChanged
        Task { @MainActor in
            UIPasteboard.general.string = code
            onChanged(computerId, code)
        }
    }

    func openUrl(url: String) {
        guard openUrls else { return }
        Task { @MainActor in
            if let target = URL(string: url) {
                HostApp.open(target)
            }
        }
    }
}

/// Live backend backed by UniFFI `po-mobile` (`Mobile` + `MobileAgents`).
@MainActor
final class CoreBackend: Backend, AccountService, ComputerDirectory, ChatService, FileBrowser, ScreenService, PersonalAgents,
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
    var agents: (any PersonalAgents)? { self }
    var admin: (any ComputerAdmin)? { nil }
    var provisioning: (any ComputerProvisioning)? { core == nil ? nil : self }
    var chatEditing: (any ChatEditing)? { nil }
    var terminal: (any TerminalService)? { nil }
    var localContent: (any LocalContent)? { nil }

    let core: Mobile?
    let personal = PersonalDirectory()
    private var personalAgentsClient: MobileAgents?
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
            pickerOrder: catalog.pickerOrder,
            quietColors: catalog.quietColors
        )
        events.bind { [weak self] change in
            self?.handle(change)
        }
        if let mobile {
            personalAgentsClient = mobile.agents(
                events: CoreAgentsListener { [weak self] cid, copiedCode in
                    self?.notifyAgentsChanged(cid, copiedCode: copiedCode)
                }
            )
        }
    }

    #if DEBUG
    private init(byoDemoMode: String) {
        let catalog = ShapeCatalog.load()
        core = nil
        let cid = ByoDemoLaunch.computerId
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
            folders: ["puppyone", "docs"]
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
            pickerOrder: catalog.pickerOrder,
            quietColors: catalog.quietColors
        )
        targets[cid] = MachineTarget(id: cid, kind: .cloud, admission: cid)
        computerNames[cid] = demoComp.name
        personalAgentsClient = debugDemoAgents(
            mode: byoDemoMode,
            computerId: cid,
            events: CoreAgentsListener(openUrls: false) { [weak self] cid, copiedCode in
                self?.notifyAgentsChanged(cid, copiedCode: copiedCode)
            }
        )
    }

    static func byoDemo(mode: String) -> CoreBackend { CoreBackend(byoDemoMode: mode) }
    #endif

    func attach(sink: any BackendSink) { self.sink = sink }

    func start() {
        if let cid = demoComputerId {
            notifyAgentsChanged(cid, copiedCode: nil)
            return
        }
        // Restore may have completed before CoreEvents.bind or sink attachment.
        handle(.account)
        handle(.computers)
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
        guard let core else { return }
        switch change {
        case .accountReset:
            personal.reset()
            targets.removeAll()
            computerNames.removeAll()
            sink?.backendDidUpdateAccount(AccountInfo(state: .signedOut, email: nil, error: nil), signedIn: false)
        case .account:
            let account = core.account()
            let signedIn = account.state == .signedIn || account.state == .offline
            if !signedIn && account.state != .restoring {
                personal.reset()
                targets.removeAll()
                computerNames.removeAll()
            }
            sink?.backendDidUpdateAccount(account, signedIn: signedIn)

        case .openUrl(let url):
            sink?.backendDidOpenSignInURL(URL(string: url))
        case .closeBrowser:
            sink?.backendDidOpenSignInURL(nil)
        case .computers:
            let loadState = core.loadState()
            let spaces = core.spaces()
            let snapshot = core.machineSnapshot()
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
            (sink as? MachineDirectorySink)?.didChangeSessionLoading(cid, loading: core.sessionsLoading(computerId: cid))
        case .sessions(let cid):
            guard let target = targets[cid], let page = core.sessionPage(target: target) else { return }
            sink?.backendDidUpdateSessions(computerId: cid, sessions: page.rows, status: page.status)
        case .files(let cid):
            sink?.backendDidUpdateFilesState(computerId: cid, state: core.filesState(computerId: cid))
        }
    }

    func notifyAgentsChanged(_ cid: String, copiedCode: String?) {
        guard targets[cid]?.kind == .cloud, let personalAgentsClient else { return }
        let name = computerNames[cid] ?? "Cloud Computer"
        let info = personalAgentsClient.computerInfo(computerId: cid, computerName: name)
        sink?.backendDidUpdateAgents(computerId: cid, info: info, copiedCode: copiedCode)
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
            let grant = try personal.folder(chat.c, chat.f, agent: true, admission: chat.admission)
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

    func openFiles(computerId: String, again: Bool) -> FilesState {
        guard let target = targets[computerId] else { return .closed }
        if target.kind == .device { return .ready }
        guard let core else { return .closed }
        core.openFiles(computerId: computerId, again: again)
        return core.filesState(computerId: computerId)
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

    func listFiles(computerId: String, path: String) async throws -> [FileEntry] {
        if try target(for: computerId).kind == .device { return try await personal.list(computerId, path: path) }
        guard let core else { return [] }
        return try await core.listFiles(computerId: computerId, path: path)
    }

    func readFile(computerId: String, path: String) async throws -> FileContent {
        if try target(for: computerId).kind == .device { return try await personal.read(computerId, path: path) }
        guard let core else { return .noPreview(kind: "file") }
        return try await core.readFile(computerId: computerId, path: path)
    }

    func versions(computerId: String, more: Bool) async throws -> VersionList {
        guard let core else { return VersionList(versions: [], hasMore: false, total: 0) }
        return try await core.versions(computerId: computerId, more: more)
    }

    func version(computerId: String, versionId: String) async throws -> VersionInfo {
        guard let core else {
            return VersionInfo(id: versionId, message: "", who: "", createdAt: nil, changes: [], changesLoaded: false, labels: [], current: false)
        }
        return try await core.version(computerId: computerId, versionId: versionId)
    }

    // MARK: ScreenService

    func openScreen(target: MachineTarget, rgba: Bool, events: any ScreenEvents) throws -> LiveScreen? {
        try core?.openScreen(
            target: target, rgba: rgba, events: events, output: events as? any VideoOutput
        )
    }

    // MARK: PersonalAgents

    func agentsInfo(computerId: String, computerName: String) -> ComputerAgentsInfo? {
        guard targets[computerId]?.kind == .cloud else { return nil }
        computerNames[computerId] = computerName
        return personalAgentsClient?.computerInfo(computerId: computerId, computerName: computerName)
    }

    func probeAgents(computerId: String) {
        guard targets[computerId]?.kind == .cloud else { return }
        personalAgentsClient?.probeStatus(computerId: computerId)
        notifyAgentsChanged(computerId, copiedCode: nil)
    }

    func selectPersonalAgent(computerId: String, cliId: String?, model: String?, effort: String?) {
        guard targets[computerId]?.kind == .cloud else { return }
        personalAgentsClient?.selectAgent(computerId: computerId, cliId: cliId, model: model, effort: effort)
        notifyAgentsChanged(computerId, copiedCode: nil)
    }

    func requestCliSignIn(computerId: String, cliId: String) {
        guard targets[computerId]?.kind == .cloud else { return }
        personalAgentsClient?.requestSignIn(computerId: computerId, cliId: cliId)
        notifyAgentsChanged(computerId, copiedCode: nil)
    }

    func reopenCliSignIn(computerId: String) {
        guard targets[computerId]?.kind == .cloud else { return }
        personalAgentsClient?.reopenSignIn(computerId: computerId)
        notifyAgentsChanged(computerId, copiedCode: nil)
    }

    func retryCli(computerId: String, cliId: String) {
        guard targets[computerId]?.kind == .cloud else { return }
        personalAgentsClient?.retry(computerId: computerId, cliId: cliId)
        notifyAgentsChanged(computerId, copiedCode: nil)
    }

    func cancelCliSignIn(computerId: String) {
        guard targets[computerId]?.kind == .cloud else { return }
        personalAgentsClient?.cancelSignIn(computerId: computerId)
        notifyAgentsChanged(computerId, copiedCode: nil)
    }
}
