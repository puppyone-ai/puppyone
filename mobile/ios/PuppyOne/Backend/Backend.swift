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

/// How the active backend serves files and version history views.
enum FilesPresentation { case remote, local }
/// How the active backend serves computer screens.
enum ScreenPresentation { case live, simulated }
/// How the active backend populates the Agent picker.
enum AgentCatalogMode { case dynamic, staticList }

/// Point-in-time state read from a `ChatHandle` and applied onto a `ChatModel`.
struct ChatSnapshot {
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

/// Live handle to one chat (core session client or sample simulator).
@MainActor
protocol ChatHandle: AnyObject {
    func snapshot() -> ChatSnapshot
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

/// Abstraction over the shared Rust core (`CoreBackend`) and the offline preview data (`SampleBackend`).
@MainActor
protocol Backend: AnyObject {
    var capabilities: Capabilities { get }
    var filesPresentation: FilesPresentation { get }
    var screenPresentation: ScreenPresentation { get }
    var agentCatalogMode: AgentCatalogMode { get }
    /// Whether chats fetch their turns asynchronously from a remote session.
    var syncsRemoteHistory: Bool { get }

    var startError: String? { get }
    var initialLoadState: LoadState { get }
    var initialSignedIn: Bool { get }
    var initialAccount: AccountInfo? { get }
    var initialUser: UserInfo { get }
    var initialPlan: PlanInfo? { get }
    var initialComputers: [Computer] { get }
    var initialChats: [ChatModel] { get }
    var shapes: [String: ShapeInfo] { get }
    var shapeOrder: [String] { get }
    var quietColors: [String] { get }

    func attach(sink: any BackendSink)
    func start()
    func shouldRequestNotifications(account: AccountInfo?, loadState: LoadState) -> Bool

    // MARK: Account
    func signIn()
    func signOut()
    func cancelSignIn()

    // MARK: Computers & Sessions
    func refresh()
    func loadSessions(computerId: String)

    // MARK: Chats
    func makeNewChatId() -> String
    func shouldAutoFocusEmptyChat(_ chat: ChatModel) -> Bool
    func canDecideApproval(chat: ChatModel, isOpen: Bool) -> Bool
    func registerChat(_ chat: ChatModel)
    func openChat(chat: ChatModel, onChange: @escaping @MainActor () -> Void) throws -> any ChatHandle
    func backgroundChatHandle(_ chatId: String) -> (any ChatHandle)?
    func renameChat(_ chatId: String, to name: String)
    func deleteChat(_ chatId: String)

    // MARK: Files & Versions
    func openFiles(computerId: String, again: Bool) -> FilesState
    func listFiles(computerId: String, path: String) async throws -> [FileEntry]
    func readFile(computerId: String, path: String) async throws -> FileContent
    func versions(computerId: String, more: Bool) async throws -> VersionList
    func version(computerId: String, versionId: String) async throws -> VersionInfo

    // MARK: Local sample files & history (default empty for CoreBackend)
    func rootFolders(computerId: String) -> [FileNode]
    func fileNode(computerId: String, path: [String]) -> FileNode?
    func fileBody(computerId: String, path: [String]) -> FileBody?
    func sampleCommits(computerId: String) -> [Commit]
    func sampleChanges(computerId: String) -> [FileChange]
    func sampleDiff(path: String, add: Int, del: Int) -> [DiffLine]
    func restoreCommit(computerId: String, commitId: String)

    // MARK: Screen
    func openScreen(computerId: String, rgba: Bool, events: any ScreenEvents) throws -> LiveScreen?

    // MARK: Personal BYO CLIs
    func agents(on computerId: String?, cached: ComputerAgentsInfo?) -> [AgentKind]
    func agentsInfo(computerId: String, computerName: String) -> ComputerAgentsInfo?
    func probeAgents(computerId: String)
    func selectPersonalAgent(computerId: String, cliId: String?, model: String?, effort: String?)
    func requestCliSignIn(computerId: String, cliId: String)
    func reopenCliSignIn(computerId: String)
    func retryCli(computerId: String, cliId: String)
    func cancelCliSignIn(computerId: String)
    func logoutCli(computerId: String, cliId: String)

    // MARK: Computer actions & terminal (sample-only)
    func wake(computerId: String)
    func sleep(computerId: String)
    func restart(computerId: String)
    func renameComputer(computerId: String, to name: String)
    func setLook(computerId: String, shape: String, color: String)
    func setSleepAfter(computerId: String, _ value: String)
    func deleteComputer(computerId: String)
    func createComputer(name: String, shape: String, color: String, size: String, region: String) -> String?
    func createProgress(computerId: String) -> Double?
    func terminalLog(computerId: String) -> [String]
    func runTerminal(computerId: String, folder: String?, line: String)
}

extension Backend {
    func start() {}
    func registerChat(_ chat: ChatModel) {}
    func backgroundChatHandle(_ chatId: String) -> (any ChatHandle)? { nil }
    func renameChat(_ chatId: String, to name: String) {}
    func deleteChat(_ chatId: String) {}

    func openFiles(computerId: String, again: Bool) -> FilesState { .closed }
    func listFiles(computerId: String, path: String) async throws -> [FileEntry] { [] }
    func readFile(computerId: String, path: String) async throws -> FileContent { .noPreview(kind: "file") }
    func versions(computerId: String, more: Bool) async throws -> VersionList { VersionList(versions: [], hasMore: false, total: 0) }
    func version(computerId: String, versionId: String) async throws -> VersionInfo {
        VersionInfo(id: versionId, message: "", who: "", createdAt: nil, changes: [], changesLoaded: false, labels: [], current: false)
    }

    func rootFolders(computerId: String) -> [FileNode] { [] }
    func fileNode(computerId: String, path: [String]) -> FileNode? { nil }
    func fileBody(computerId: String, path: [String]) -> FileBody? { nil }
    func sampleCommits(computerId: String) -> [Commit] { [] }
    func sampleChanges(computerId: String) -> [FileChange] { [] }
    func sampleDiff(path: String, add: Int, del: Int) -> [DiffLine] { DiffLine.generic(path: path, add: add, del: del) }
    func restoreCommit(computerId: String, commitId: String) {}

    func openScreen(computerId: String, rgba: Bool, events: any ScreenEvents) throws -> LiveScreen? { nil }

    func agentsInfo(computerId: String, computerName: String) -> ComputerAgentsInfo? { nil }
    func probeAgents(computerId: String) {}
    func selectPersonalAgent(computerId: String, cliId: String?, model: String?, effort: String?) {}
    func requestCliSignIn(computerId: String, cliId: String) {}
    func reopenCliSignIn(computerId: String) {}
    func retryCli(computerId: String, cliId: String) {}
    func cancelCliSignIn(computerId: String) {}
    func logoutCli(computerId: String, cliId: String) {}

    func wake(computerId: String) {}
    func sleep(computerId: String) {}
    func restart(computerId: String) {}
    func renameComputer(computerId: String, to name: String) {}
    func setLook(computerId: String, shape: String, color: String) {}
    func setSleepAfter(computerId: String, _ value: String) {}
    func deleteComputer(computerId: String) {}
    func createComputer(name: String, shape: String, color: String, size: String, region: String) -> String? { nil }
    func createProgress(computerId: String) -> Double? { nil }
    func terminalLog(computerId: String) -> [String] { [] }
    func runTerminal(computerId: String, folder: String?, line: String) {}
}
