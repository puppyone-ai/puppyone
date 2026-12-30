import Foundation

/// What the UI may offer. Derived from the services the active backend provides, so a control is only
/// shown when a service stands behind it (a button can never be visible and silently do nothing).
struct Capabilities: Equatable {
    /// Wake, sleep, restart, rename, look, Sleep After and delete on a computer (`ComputerAdmin`).
    var computerActions: Bool
    /// New computers (`ComputerProvisioning`).
    var createComputer: Bool
    /// The terminal sheet (`TerminalService`).
    var terminal: Bool
    /// Rename and delete chats (`ChatEditing`).
    var chatEdits: Bool
    /// Attachments in the composer (`ChatService.acceptsAttachments`).
    var attachments: Bool
    /// Cloud workspace files and saved versions (`FileBrowser`).
    var remoteFiles: Bool
    /// Live cloud screens (`ScreenService`).
    var liveScreen: Bool
    /// The user's own CLIs and their device-code sign-in (`PersonalAgents`).
    var personalAgents: Bool
    /// Offline files, commits and diffs (`LocalContent`).
    var localFiles: Bool

    @MainActor
    init(_ backend: any Backend) {
        computerActions = backend.admin != nil
        createComputer = backend.provisioning != nil
        terminal = backend.terminal != nil
        chatEdits = backend.chatEditing != nil
        attachments = backend.chats.acceptsAttachments
        remoteFiles = backend.files != nil
        liveScreen = backend.screen != nil
        personalAgents = backend.agents != nil
        localFiles = backend.localContent != nil
    }
}

/// Static + initial snapshot supplied by a backend when creating `AppStore`.
struct BackendInitialState {
    var startError: String?
    var loadState: LoadState
    var signedIn: Bool
    var account: AccountInfo?
    var user: UserInfo
    var plan: PlanInfo?
    var computers: [Computer]
    var chats: [ChatModel]
    var foldedComputers: Set<String>
    var shapes: [String: ShapeInfo]
    var shapeOrder: [String]
    var pickerOrder: [String]
    var quietColors: [String]
}

/// Point-in-time state read from a `ChatHandle` and applied onto a `ChatModel`.
struct ChatSnapshot: Sendable {
    var turns: [Turn]
    var state: ChatState
    var sessionId: String?
    var title: String?
    var timeLabel: String?
    var approvalId: String?
    var teammate: Bool
    var error: String?
    /// The saved conversation is still being read.
    var loading = false
    var reaching: Reaching? = nil
    var needsAnswer = false
}

/// Tracks monotonic refresh generations per chat so out-of-order async snapshots never overwrite newer state.
struct SnapshotGate {
    private var latest: [String: UInt64] = [:]
    private var nextValue: UInt64 = 0

    mutating func begin(for chatId: String) -> UInt64 {
        nextValue &+= 1
        latest[chatId] = nextValue
        return nextValue
    }

    func isCurrent(_ generation: UInt64, for chatId: String) -> Bool {
        latest[chatId] == generation
    }

    mutating func invalidate(for chatId: String) {
        nextValue &+= 1
        latest[chatId] = nextValue
    }

    mutating func invalidateAll() {
        latest.removeAll()
    }
}

@MainActor
protocol ChatSelection {
    func refreshHistory() -> Bool
    func choose(cliId: String?, model: String?, effort: String?) -> Bool
}

@MainActor
protocol PushRegistration {
    func updatePush(token: String, approvals: Bool, finished: Bool) async -> Bool
    func updateActivity(token: String, activity: String, computer: String, session: String, enabled: Bool) async -> Bool
}

/// Live handle to one chat (core session client or sample simulator).
@MainActor
protocol ChatHandle: AnyObject {
    func snapshot() async -> ChatSnapshot
    func send(text: String, attachments: [String]) throws
    func stop()
    func approve(requestId: String, decision: Decision)
    func leave()
}

/// The handle owning the refused request also owns its original typed parts.
@MainActor
protocol ChatSubmissionRetry: ChatHandle {
    func retryRefused(requestId: String) throws
}

/// Events delivered from a `Backend` to `AppStore` on the main actor.
@MainActor
protocol BackendSink: AnyObject {
    func backendDidUpdateAccount(_ account: AccountInfo, signedIn: Bool)
    func backendDidOpenSignInURL(_ url: URL?)
    func backendDidUpdateComputers(_ computers: [Computer], spaces: [SpaceInfo], loadState: LoadState)
    func backendDidUpdateSessions(computerId: String, sessions: [SessionInfo])
    func backendDidUpdateFilesState(computerId: String, state: FilesState)
    func backendDidChangeChat(_ chatId: String, immediate: Bool)
    func backendDidUpdateAgents(computerId: String, info: ComputerAgentsInfo, copiedCode: String?)
}

// MARK: - Focused Service Protocols

/// Sign-in lifecycle and notification authorization rules.
@MainActor
protocol AccountService: AnyObject {
    func signIn()
    func signOut()
    func cancelSignIn()
    func shouldRequestNotifications(account: AccountInfo?, loadState: LoadState) -> Bool
}

/// Refreshing computers and loading session lists per computer.
@MainActor
protocol ComputerDirectory: AnyObject {
    func refresh()
    func loadSessions(computerId: String)
}

/// Opening and managing chat handles and agent catalog lookup.
@MainActor
protocol ChatService: AnyObject {
    var syncsRemoteHistory: Bool { get }
    /// Whether `ChatHandle.send` passes attachments on.
    var acceptsAttachments: Bool { get }
    func makeNewChatId() -> String
    func shouldAutoFocusEmptyChat(_ chat: ChatModel) -> Bool
    func canDecideApproval(chat: ChatModel, isOpen: Bool) -> Bool
    func openChat(chat: ChatModel, onChange: @escaping @MainActor @Sendable () -> Void) throws -> any ChatHandle
    func existingChatHandle(_ chatId: String) -> (any ChatHandle)?
    func availableAgents(on computerId: String?, cached: ComputerAgentsInfo?) -> [AgentKind]
}

protocol FileWatch: Sendable {
    func nextChange(visibleBytes: UInt64) async throws -> Bool
    func stop()
}

/// Remote workspace files and saved version history (implemented by `CoreBackend`).
@MainActor
protocol FileBrowser: AnyObject {
    var fileAccount: String? { get }
    func fileGrants() -> (read: Set<String>, write: Set<String>)
    func preview(computerId: String, path: [String]) async throws -> MobileFilePreview
    func watchFile(computerId: String, path: [String]) async throws -> any FileWatch
    func edit(computerId: String, path: [String]) async throws -> FileWriter
    func openFiles(computerId: String, again: Bool) -> FilesState
    func listFiles(computerId: String, path: String) async throws -> [FileEntry]
    func readFile(computerId: String, path: String) async throws -> FileContent
    func versions(computerId: String, more: Bool) async throws -> VersionList
    func version(computerId: String, versionId: String) async throws -> VersionInfo
}

/// Live RFB screen streams (implemented by `CoreBackend`).
@MainActor
protocol ScreenService: AnyObject {
    func openScreen(computerId: String, rgba: Bool, events: any ScreenEvents) throws -> LiveScreen?
}

/// Personal BYO CLI discovery, model selection, and device-code sign-in (implemented by `CoreBackend`).
@MainActor
protocol PersonalAgents: AnyObject {
    func agentsInfo(computerId: String, computerName: String) -> ComputerAgentsInfo?
    func probeAgents(computerId: String)
    func selectPersonalAgent(computerId: String, cliId: String?, model: String?, effort: String?)
    func requestCliSignIn(computerId: String, cliId: String)
    func reopenCliSignIn(computerId: String)
    func retryCli(computerId: String, cliId: String)
    func cancelCliSignIn(computerId: String)
}

/// Changes to an existing computer, not yet exported by the bridge (only `SampleBackend`).
@MainActor
protocol ComputerAdmin: AnyObject {
    func wake(computerId: String)
    func sleep(computerId: String)
    func restart(computerId: String)
    func renameComputer(computerId: String, to name: String)
    func setLook(computerId: String, shape: String, color: String)
    func setSleepAfter(computerId: String, _ value: String)
    func deleteComputer(computerId: String)
}

/// Making new cloud computers and following their set-up.
@MainActor
protocol ComputerProvisioning: AnyObject {
    /// Whether a new computer's size and region can be chosen (the cloud picks them for now).
    var choosesSizeAndRegion: Bool { get }
    /// Makes the computer and returns its id. `operation` is one id per intent: a retried tap reuses it,
    /// so it never makes two.
    func createComputer(name: String, shape: String, color: String, size: String, region: String,
                        organizationId: String?,
                        operation: String) async throws -> String
    func createProgress(computerId: String) -> Double?
}

/// Renaming and deleting chats, not yet exported by the bridge (only `SampleBackend`).
@MainActor
protocol ChatEditing: AnyObject {
    func renameChat(_ chatId: String, to name: String)
    func deleteChat(_ chatId: String)
}

/// A simulated shell on a computer (only `SampleBackend`).
@MainActor
protocol TerminalService: AnyObject {
    func terminalLog(computerId: String) -> [String]
    func runTerminal(computerId: String, folder: String?, line: String)
}

/// Offline local-only files, git history and diffs (only `SampleBackend`).
@MainActor
protocol LocalContent: AnyObject {
    func rootFolders(computerId: String) -> [FileNode]
    func fileNode(computerId: String, path: [String]) -> FileNode?
    func fileBody(computerId: String, path: [String]) -> FileBody?
    func commits(computerId: String) -> [Commit]
    func changes(computerId: String) -> [FileChange]
    func diff(path: String, add: Int, del: Int) -> [DiffLine]
    func restoreCommit(computerId: String, commitId: String)
}

// MARK: - Root Backend Composition

/// Composes the required and optional services of an active backend without silent empty defaults.
@MainActor
protocol Backend: AnyObject {
    var initialState: BackendInitialState { get }

    var account: any AccountService { get }
    var directory: any ComputerDirectory { get }
    var chats: any ChatService { get }

    var files: (any FileBrowser)? { get }
    var screen: (any ScreenService)? { get }
    var agents: (any PersonalAgents)? { get }
    var admin: (any ComputerAdmin)? { get }
    var provisioning: (any ComputerProvisioning)? { get }
    var chatEditing: (any ChatEditing)? { get }
    var terminal: (any TerminalService)? { get }
    var localContent: (any LocalContent)? { get }

    func attach(sink: any BackendSink)
    func start()
}
