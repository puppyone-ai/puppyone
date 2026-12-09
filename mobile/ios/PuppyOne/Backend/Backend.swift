import Foundation

/// Actions the active backend supports; views hide controls whose capability is false.
struct Capabilities: Equatable {
    /// Rename, look, sleep, wake, restart, delete, and Sleep After on a computer.
    var computerActions: Bool
    var createComputer: Bool
    var terminal: Bool
    /// Rename and delete chats.
    var chatEdits: Bool
    var attachments: Bool

    static let all = Capabilities(computerActions: true, createComputer: true, terminal: true, chatEdits: true, attachments: true)
    static let real = Capabilities(computerActions: false, createComputer: false, terminal: false, chatEdits: false, attachments: false)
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
    var canAllowAlways: Bool
    var teammate: Bool
    var error: String?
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

/// Live handle to one chat (core session client or sample simulator).
@MainActor
protocol ChatHandle: AnyObject {
    func snapshot() async -> ChatSnapshot
    func send(text: String, attachments: [String]) throws
    func stop()
    func approve(requestId: String, decision: Decision)
    func leave()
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
    func makeNewChatId() -> String
    func shouldAutoFocusEmptyChat(_ chat: ChatModel) -> Bool
    func canDecideApproval(chat: ChatModel, isOpen: Bool) -> Bool
    func openChat(chat: ChatModel, onChange: @escaping @MainActor @Sendable () -> Void) throws -> any ChatHandle
    func existingChatHandle(_ chatId: String) -> (any ChatHandle)?
    func availableAgents(on computerId: String?, cached: ComputerAgentsInfo?) -> [AgentKind]
}

/// Remote workspace files and saved version history (implemented by `CoreBackend`).
@MainActor
protocol FileBrowser: AnyObject {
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
    func logoutCli(computerId: String, cliId: String)
}

/// Computer and chat mutations not yet exported by bridge (currently implemented by `SampleBackend`).
@MainActor
protocol ComputerAdmin: AnyObject {
    func wake(computerId: String)
    func sleep(computerId: String)
    func restart(computerId: String)
    func renameComputer(computerId: String, to name: String)
    func setLook(computerId: String, shape: String, color: String)
    func setSleepAfter(computerId: String, _ value: String)
    func deleteComputer(computerId: String)
    func createComputer(name: String, shape: String, color: String, size: String, region: String) -> String?
    func createProgress(computerId: String) -> Double?
    func renameChat(_ chatId: String, to name: String)
    func deleteChat(_ chatId: String)
}

/// Offline local-only files, git history, diffs, and simulated terminal (only `SampleBackend`).
@MainActor
protocol LocalContent: AnyObject {
    func rootFolders(computerId: String) -> [FileNode]
    func fileNode(computerId: String, path: [String]) -> FileNode?
    func fileBody(computerId: String, path: [String]) -> FileBody?
    func commits(computerId: String) -> [Commit]
    func changes(computerId: String) -> [FileChange]
    func diff(path: String, add: Int, del: Int) -> [DiffLine]
    func restoreCommit(computerId: String, commitId: String)
    func terminalLog(computerId: String) -> [String]
    func runTerminal(computerId: String, folder: String?, line: String)
}

// MARK: - Root Backend Composition

/// Composes the required and optional services of an active backend without silent empty defaults.
@MainActor
protocol Backend: AnyObject {
    var capabilities: Capabilities { get }
    var initialState: BackendInitialState { get }

    var account: any AccountService { get }
    var directory: any ComputerDirectory { get }
    var chats: any ChatService { get }

    var files: (any FileBrowser)? { get }
    var screen: (any ScreenService)? { get }
    var agents: (any PersonalAgents)? { get }
    var admin: (any ComputerAdmin)? { get }
    var localContent: (any LocalContent)? { get }

    func attach(sink: any BackendSink)
    func start()
}
