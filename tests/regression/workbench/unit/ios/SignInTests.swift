import XCTest
@testable import PuppyOne

/// Sign-in, sign-out, cancellation, and session-expiry lifecycle tests on `AppStore` and `SampleBackend`.
@MainActor
final class SignInTests: XCTestCase {
    // MARK: - Test Doubles

    private final class TrackingChatHandle: ChatHandle {
        private var continuations: [CheckedContinuation<ChatSnapshot, Never>] = []
        private var waiters: [CheckedContinuation<Void, Never>] = []
        private(set) var leaveCount = 0

        func snapshot() async -> ChatSnapshot {
            await withCheckedContinuation { cont in
                continuations.append(cont)
                if !waiters.isEmpty {
                    waiters.removeFirst().resume()
                }
            }
        }

        func waitUntilPending(_ target: Int) async {
            while continuations.count < target {
                await withCheckedContinuation { cont in
                    waiters.append(cont)
                }
            }
        }

        func resolve(at index: Int, title: String) {
            continuations[index].resume(returning: ChatSnapshot(
                turns: [],
                state: .done,
                sessionId: "sess-1",
                title: title,
                timeLabel: "Now",
                approvalId: nil,
                readOnly: false,
                error: nil
            ))
        }

        func send(text: String, attachments: [String]) throws {}
        func stop() {}
        func approve(requestId: String, decision: Decision) {}
        func leave() { leaveCount += 1 }
    }

    private final class FakeAccountBackend: Backend, AccountService, ComputerDirectory, ChatService {
        let initialState: BackendInitialState
        let syncsRemoteHistory = true
        let acceptsAttachments = false

        var account: any AccountService { self }
        var directory: any ComputerDirectory { self }
        var chats: any ChatService { self }
        var files: (any FileBrowser)? { nil }
        var screen: (any ScreenService)? { nil }
        var agents: (any CloudAgentService)? { nil }
        var admin: (any ComputerAdmin)? { nil }
        var provisioning: (any ComputerProvisioning)? { nil }
        var chatEditing: (any ChatEditing)? { nil }
        var terminal: (any TerminalService)? { nil }
        var localContent: (any LocalContent)? { nil }

        private(set) var signInCalls = 0
        private(set) var signOutCalls = 0
        private(set) var cancelSignInCalls = 0
        private(set) var refreshCalls = 0
        private(set) var historyReads: [String] = []
        weak var sink: (any BackendSink)?

        init(signedIn: Bool = false, accountState: AccountState = .signedOut, email: String? = nil) {
            initialState = BackendInitialState(
                startError: nil,
                loadState: .idle,
                signedIn: signedIn,
                account: AccountInfo(state: accountState, login: signedIn ? "first" : nil, email: email, error: nil),
                user: UserInfo(name: "", email: email ?? ""),
                plan: nil,
                computers: [],
                chats: [],
                foldedComputers: [],
                shapes: [:],
                shapeOrder: [],
                quietColors: []
            )
        }

        func attach(sink: any BackendSink) { self.sink = sink }
        func start() {}

        func signIn() { signInCalls += 1 }
        func signOut() { signOutCalls += 1 }
        func cancelSignIn() { cancelSignInCalls += 1 }

        func shouldRequestNotifications(account: AccountInfo?, loadState: LoadState) -> Bool {
            account?.state == .signedIn && loadState == .ready
        }

        func refresh() { refreshCalls += 1 }
        func loadSessions(computerId: String) { historyReads.append(computerId) }

        func makeNewChatId() -> String { "new-test-chat" }
        func shouldAutoFocusEmptyChat(_ chat: ChatModel) -> Bool { false }
        func canDecideApproval(chat: ChatModel, isOpen: Bool) -> Bool { false }
        func openChat(chat: ChatModel, onChange: @escaping @MainActor @Sendable () -> Void) throws -> any ChatHandle {
            TrackingChatHandle()
        }
        func existingChatHandle(_ chatId: String) -> (any ChatHandle)? { nil }
        func availableAgents(on computerId: String?, cached: ComputerAgentsInfo?) -> [AgentKind] { [.puppy] }
    }

    func testRefreshTargetsOnlyTheVisibleFeatureAndMachine() {
        let backend = FakeAccountBackend(signedIn: true, accountState: .signedIn)
        let store = AppStore(backend: backend, preferences: Preferences.ephemeral())
        store.backendDidUpdateComputers([makeComputer("a"), makeComputer("b")], spaces: [], loadState: .ready)
        store.navigator.openComputer("a", tab: .files)
        let space = store.workspace("a")
        XCTAssertNil(space.screen)
        XCTAssertNil(store.workspaces["b"])
        store.refresh(.files, on: "a")
        store.refresh(.chats, on: "a") // stale gesture
        store.refresh(.chats, on: "b")
        XCTAssertEqual(space.files.refreshID, 1)
        XCTAssertEqual(space.chats.refreshID, 0)
        XCTAssertTrue(backend.historyReads.isEmpty)
        store.navigator.selectTab(.screen, on: "a")
        store.refresh(.screen, on: "a")
        XCTAssertNil(space.screen)
        XCTAssertTrue(backend.historyReads.isEmpty)
        store.navigator.selectTab(.chats, on: "a")
        store.refresh(.chats, on: "a")
        XCTAssertEqual(backend.historyReads, ["a"])
        XCTAssertEqual(space.chats.refreshID, 1)
        XCTAssertEqual(space.files.refreshID, 1)
        XCTAssertEqual(backend.refreshCalls, 0)
        store.reload()
        XCTAssertEqual(backend.refreshCalls, 1)
        XCTAssertEqual(backend.historyReads, ["a", "a", "b"])
    }

    private func makeComputer(_ id: String = "comp-1", name: String = "Studio") -> Computer {
        Computer(
            id: id,
            name: name,
            shape: "imacg3",
            color: "#5D7D9C",
            kind: "cloud",
            status: .running,
            size: nil,
            region: nil,
            hw: nil,
            seen: nil,
            folders: []
        )
    }

    private func makeAgentsInfo(_ id: String = "comp-1") -> ComputerAgentsInfo {
        ComputerAgentsInfo(
            target: MachineTarget(id: id, kind: .cloud, admission: "first"),
            selectedCli: nil,
            unsupported: false,
            busy: false,
            vmRunning: true,
            elapsedSecs: nil,
            clis: [],
            status: nil
        )
    }

    // MARK: - Sign In

    func testSignInFlowOpensBrowserClosesOnSuccessAndGatesNotifications() throws {
        let backend = FakeAccountBackend()
        let store = AppStore(backend: backend, preferences: Preferences.ephemeral())

        XCTAssertFalse(store.signedIn)
        XCTAssertEqual(store.account?.state, .signedOut)
        XCTAssertNil(store.signInURL)
        XCTAssertFalse(store.askForNotifications)

        // Start sign-in: delegates to AccountService and shows sign-in URL in Safari sheet.
        store.signIn()
        XCTAssertEqual(backend.signInCalls, 1)

        let url = try XCTUnwrap(URL(string: "https://puppyone.ai/login?code_challenge=abc"))
        store.backendDidUpdateAccount(AccountInfo(state: .signingIn, login: nil, email: nil, error: nil))
        store.backendDidOpenSignInURL(url)
        XCTAssertEqual(store.account?.state, .signingIn)
        XCTAssertEqual(store.signInURL, url)
        XCTAssertFalse(store.signedIn)
        XCTAssertFalse(store.askForNotifications)

        // Callback succeeds: browser closes, user profile derives display name from email.
        store.backendDidOpenSignInURL(nil)
        store.backendDidUpdateAccount(
            AccountInfo(state: .signedIn, login: "first", email: "alice@puppyone.ai", error: nil)
        )
        XCTAssertNil(store.signInURL)
        XCTAssertTrue(store.signedIn)
        XCTAssertEqual(store.account?.state, .signedIn)
        XCTAssertEqual(store.user.email, "alice@puppyone.ai")
        XCTAssertEqual(store.user.name, "Alice")

        // Notifications wait until computers finish loading.
        XCTAssertFalse(store.askForNotifications)
        store.backendDidUpdateComputers([makeComputer()], spaces: [], loadState: .loading)
        XCTAssertFalse(store.askForNotifications)
        store.backendDidUpdateComputers([makeComputer()], spaces: [], loadState: .ready)
        XCTAssertTrue(store.askForNotifications)
    }

    func testCancelSignInClearsBrowserURLAndDelegatesToBackend() throws {
        let backend = FakeAccountBackend()
        let store = AppStore(backend: backend, preferences: Preferences.ephemeral())
        let url = try XCTUnwrap(URL(string: "https://puppyone.ai/login"))

        store.backendDidUpdateAccount(AccountInfo(state: .signingIn, login: nil, email: nil, error: nil))
        store.backendDidOpenSignInURL(url)
        XCTAssertEqual(store.signInURL, url)

        store.cancelSignIn()
        XCTAssertNil(store.signInURL)
        XCTAssertEqual(backend.cancelSignInCalls, 1)
    }

    // MARK: - Sign Out

    func testSignOutDelegatesToBackendAndWipesAccountSessionState() {
        let backend = FakeAccountBackend(signedIn: true, accountState: .signedIn, email: "alice@puppyone.ai")
        let store = AppStore(backend: backend, preferences: Preferences.ephemeral())
        let handle = TrackingChatHandle()

        store.backendDidUpdateComputers([makeComputer("comp-1")], spaces: [], loadState: .ready)
        store.backendDidUpdateSessions(computerId: "comp-1", sessions: [
            SessionInfo(
                id: "sess-1",
                computerId: "comp-1",
                title: "Active chat",
                agentId: "puppy",
                ownerName: nil,
                updatedAt: "2026-12-11T01:00:00Z",
                shared: false
            )
        ])
        let space = store.workspace("comp-1")
        guard let chatId = store.directory.chats(on: "comp-1").first(where: { $0.sessionId == "sess-1" })?.id else {
            return XCTFail("Expected a saved chat")
        }
        space.chats.open[chatId] = handle
        store.navigator.path = [.computer("comp-1"), .chat(chatId)]
        space.files.state = .ready
        store.computerAgents["comp-1"] = makeAgentsInfo("comp-1")

        store.signOut()
        XCTAssertEqual(backend.signOutCalls, 1)
        XCTAssertEqual(handle.leaveCount, 1)
        XCTAssertTrue(space.chats.open.isEmpty)

        store.backendDidUpdateAccount(AccountInfo(state: .signedOut, login: nil, email: nil, error: nil))

        XCTAssertFalse(store.signedIn)
        XCTAssertEqual(handle.leaveCount, 1)
        XCTAssertTrue(space.chats.open.isEmpty)
        XCTAssertTrue(space.screen == nil)
        XCTAssertTrue(store.navigator.path.isEmpty)
        XCTAssertTrue(store.directory.computers.isEmpty)
        XCTAssertTrue(store.directory.chatsById.isEmpty)
        XCTAssertTrue(store.workspaces.isEmpty)
        XCTAssertTrue(store.computerAgents.isEmpty)
        XCTAssertFalse(store.askForNotifications)
    }

    // MARK: - Session Expiry, Restoring, Offline, Blocked

    func testSessionExpiryPreservesErrorClearsStateAndDiscardsInFlightChatRead() async {
        let backend = FakeAccountBackend(signedIn: true, accountState: .signedIn, email: "alice@puppyone.ai")
        let store = AppStore(backend: backend, preferences: Preferences.ephemeral())
        let handle = TrackingChatHandle()

        store.backendDidUpdateComputers([makeComputer("comp-1")], spaces: [], loadState: .ready)
        store.backendDidUpdateSessions(computerId: "comp-1", sessions: [
            SessionInfo(
                id: "sess-1",
                computerId: "comp-1",
                title: "Before expiry",
                agentId: "puppy",
                ownerName: nil,
                updatedAt: "2026-12-11T01:00:00Z",
                shared: false
            )
        ])
        let space = store.workspace("comp-1")
        guard let chatId = store.directory.chats(on: "comp-1").first(where: { $0.sessionId == "sess-1" })?.id else {
            return XCTFail("Expected a saved chat")
        }
        space.chats.open[chatId] = handle
        store.navigator.path = [.chat(chatId)]
        space.files.state = .ready

        let pendingRead = Task { await store.chats(for: chatId)?.refreshChatAsync(chatId) }
        await handle.waitUntilPending(1)

        let expiryMessage = "Sign-in credentials expired or were revoked. Sign in again."
        store.backendDidUpdateAccount(
            AccountInfo(state: .signedOut, login: nil, email: nil, error: expiryMessage)
        )

        XCTAssertFalse(store.signedIn)
        XCTAssertEqual(store.account?.state, .signedOut)
        XCTAssertEqual(store.account?.error, expiryMessage)
        XCTAssertEqual(handle.leaveCount, 1)
        XCTAssertTrue(space.chats.open.isEmpty)
        XCTAssertTrue(store.directory.computers.isEmpty)
        XCTAssertTrue(store.directory.chatsById.isEmpty)
        XCTAssertTrue(store.navigator.path.isEmpty)
        XCTAssertTrue(store.workspaces.isEmpty)
        XCTAssertFalse(store.askForNotifications)

        // Resolving the stale read after session expiry must not resurrect state.
        handle.resolve(at: 0, title: "Stale title")
        await pendingRead.value
        XCTAssertNil(store.directory.chat(chatId))
        XCTAssertTrue(store.directory.chatsById.isEmpty)
    }

    func testOfflineKeepsSessionRestoringDoesNotWipeAndBlockedWipes() {
        let backend = FakeAccountBackend(signedIn: true, accountState: .signedIn, email: "alice@puppyone.ai")
        let store = AppStore(backend: backend, preferences: Preferences.ephemeral())
        store.backendDidUpdateComputers([makeComputer("comp-1")], spaces: [], loadState: .ready)
        store.navigator.path = [.computer("comp-1")]

        // Offline keeps the user signed in and retains computers, but pauses notification prompting.
        store.backendDidUpdateAccount(AccountInfo(state: .offline, login: "first", email: "alice@puppyone.ai", error: nil))
        XCTAssertTrue(store.signedIn)
        XCTAssertEqual(store.directory.computers.count, 1)
        XCTAssertEqual(store.navigator.path, [.computer("comp-1")])
        XCTAssertFalse(store.askForNotifications)

        // Restoring must not wipe loaded state while checking a saved session.
        store.backendDidUpdateAccount(AccountInfo(state: .restoring, login: nil, email: nil, error: nil))
        XCTAssertFalse(store.signedIn)
        XCTAssertEqual(store.directory.computers.count, 1)
        XCTAssertEqual(store.navigator.path, [.computer("comp-1")])

        // Transitioning from signed-in to blocked (Keychain unavailable) wipes state and keeps error.
        store.backendDidUpdateAccount(AccountInfo(state: .signedIn, login: "first", email: "alice@puppyone.ai", error: nil))
        store.backendDidUpdateAccount(
            AccountInfo(state: .blocked, login: nil, email: nil, error: "Secure storage unavailable")
        )
        XCTAssertFalse(store.signedIn)
        XCTAssertEqual(store.account?.state, .blocked)
        XCTAssertEqual(store.account?.error, "Secure storage unavailable")
        XCTAssertTrue(store.directory.computers.isEmpty)
        XCTAssertTrue(store.navigator.path.isEmpty)
    }

    func testFailedRestoreCannotLeavePriorWorkspacesOrPlacesAttached() {
        let backend = FakeAccountBackend(signedIn: true, accountState: .signedIn, email: "alice@example.org")
        let store = AppStore(backend: backend, preferences: Preferences.ephemeral())
        store.backendDidUpdateComputers([makeComputer("pc")], spaces: [], loadState: .ready)
        store.navigator.path = [.computer("pc")]
        let handle = TrackingChatHandle()
        store.workspace("pc").chats.open["old"] = handle
        store.backendDidUpdateAccount(AccountInfo(state: .restoring, login: nil, email: nil, error: nil))
        XCTAssertEqual(handle.leaveCount, 1)
        XCTAssertEqual(store.directory.computers.count, 1)
        XCTAssertFalse(store.signedIn)
        store.backendDidUpdateAccount(AccountInfo(state: .blocked, login: nil, email: nil, error: "Unavailable"))
        XCTAssertEqual(store.account?.error, "Unavailable")
        XCTAssertTrue(store.directory.computers.isEmpty)
        XCTAssertTrue(store.workspaces.isEmpty)
        XCTAssertTrue(store.navigator.path.isEmpty)
        XCTAssertEqual(handle.leaveCount, 1)
    }

    func testDirectReplacementWithSameEmailResetsExactlyOnce() {
        let email = "alice@example.org"
        let backend = FakeAccountBackend(signedIn: true, accountState: .signedIn, email: email)
        let store = AppStore(backend: backend, preferences: Preferences.ephemeral())
        store.backendDidUpdateComputers([makeComputer("pc")], spaces: [], loadState: .ready)
        store.navigator.path = [.computer("pc")]
        store.directory.folded.insert("pc")
        store.computerAgents["pc"] = makeAgentsInfo("pc")
        let handle = TrackingChatHandle()
        store.workspace("pc").chats.open["old"] = handle
        let second = AccountInfo(state: .signedIn, login: "second", email: email, error: nil)
        store.backendDidUpdateAccount(second)
        XCTAssertTrue(store.signedIn)
        XCTAssertEqual(store.user.email, email)
        XCTAssertEqual(handle.leaveCount, 1)
        XCTAssertTrue(store.directory.computers.isEmpty)
        XCTAssertTrue(store.directory.folded.isEmpty)
        XCTAssertTrue(store.computerAgents.isEmpty)
        XCTAssertTrue(store.navigator.path.isEmpty)
        XCTAssertFalse(store.askForNotifications)

        store.backendDidUpdateComputers([makeComputer("new")], spaces: [], loadState: .ready)
        store.backendDidUpdateAccount(second)
        XCTAssertEqual(store.directory.computers.map(\.id), ["new"])
        XCTAssertTrue(store.askForNotifications)
    }

    // MARK: - SampleBackend round-trip

    func testSampleBackendSignOutAndSignInRoundTrip() {
        let store = AppStore.sample()
        let initialEmail = store.user.email
        XCTAssertTrue(store.signedIn)
        XCTAssertFalse(store.directory.computers.isEmpty)

        store.signOut()
        XCTAssertFalse(store.signedIn)
        XCTAssertEqual(store.account?.state, .signedOut)
        XCTAssertTrue(store.directory.computers.isEmpty)
        XCTAssertTrue(store.directory.chatsById.isEmpty)

        store.signIn()
        XCTAssertTrue(store.signedIn)
        XCTAssertEqual(store.account?.state, .signedIn)
        XCTAssertEqual(store.user.email, initialEmail)
    }
}
