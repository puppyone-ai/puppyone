import Foundation
import UserNotifications

/// What views may ask of the account, chats, computers and screens. Views call these instead of
/// reaching into `backend`. Each action whose service may be missing is behind a `capabilities`
/// flag derived from that same service, so a visible control always has something behind it.
extension AppStore {
    // MARK: Loading, files and agents

    func reload() {
        guard signedIn else { return }
        backend.directory.refresh()
        for space in Array(workspaces.values) { space.chats.refreshHistory() }
        for c in directory.computers {
            backend.directory.loadSessions(computerId: c.id)
        }
    }

    func cancelSignIn() {
        signInURL = nil
        backend.account.cancelSignIn()
    }

    func agents(on cid: String?) -> [AgentKind] {
        backend.chats.availableAgents(on: cid, cached: cid.flatMap { agentsInfo(for: $0) })
    }

    func agentsInfo(for cid: String) -> ComputerAgentsInfo? {
        guard signedIn, !signingOut, let computer = directory.computer(cid),
              let target = computer.target, target.kind == .cloud else { return nil }
        if let cached = computerAgents[cid], cached.target == target { return cached }
        return backend.agents?.agentsInfo(target: target, computerName: computer.name)
    }

    func deleteComputer(_ cid: String) {
        backend.admin?.deleteComputer(computerId: cid)
        navigator.removeComputerRoutes(cid)
    }

    // MARK: Account

    func signIn() {
        backend.account.signIn()
    }

    func registerPush(_ token: String? = nil) async {
        if let token { pushToken = token }
        guard signedIn, !signingOut, let token = pushToken, let service = backend as? any PushRegistration else { return }
        pushRevision += 1
        let revision = pushRevision
        let settings = await UNUserNotificationCenter.current().notificationSettings()
        guard revision == pushRevision else { return }
        let allowed = settings.authorizationStatus == .authorized || settings.authorizationStatus == .provisional
        let approvals = allowed && preferences.notifyNeedsMe
        let finished = allowed && preferences.notifyFinish
        let registered = await service.updatePush(token: token, approvals: approvals, finished: finished)
        guard revision == pushRevision else { return }
        pushReady = registered && (approvals || finished)
        LiveActivities.sync(self)
    }

    func resetPush() {
        pushRevision += 1
        pushReady = false
        signingOut = false
        ActivityTokens.reset()
        UNUserNotificationCenter.current().removeAllDeliveredNotifications()
        UNUserNotificationCenter.current().removeAllPendingNotificationRequests()
    }

    /// Stop network readers and input before the push withdrawal can suspend.
    /// Keep drafts and navigation while restoring the same login.
    func pauseAccount() {
        backend.agents?.disconnectAgents()
        workspaces.values.forEach { $0.stopReaders() }
        deviceAccess?.reset()
        pushRevision += 1
        pushReady = false
        ActivityTokens.reset()
    }

    func signOut() {
        guard !signingOut else { return }
        signingOut = true
        pauseAccount()
        let revision = pushRevision
        guard let token = pushToken, let service = backend as? any PushRegistration else {
            backend.account.signOut()
            return
        }
        // The bridge bounds this best-effort request, including offline sign-out.
        Task {
            guard pushRevision == revision else { return }
            _ = await service.updatePush(token: token, approvals: false, finished: false)
            if pushRevision == revision { backend.account.signOut() }
        }
    }

    // MARK: Chats

    /// Whether an empty chat fetches its turns from a remote session (show a spinner, not a blank page).
    var syncsRemoteHistory: Bool {
        backend.chats.syncsRemoteHistory
    }

    func shouldAutoFocusEmptyChat(_ chat: ChatModel) -> Bool {
        backend.chats.shouldAutoFocusEmptyChat(chat)
    }

    // MARK: Computers (`capabilities.computerActions`)

    func wakeComputer(_ cid: String) {
        backend.admin?.wake(computerId: cid)
    }

    func sleepComputer(_ cid: String) {
        backend.admin?.sleep(computerId: cid)
    }

    func restartComputer(_ cid: String) {
        backend.admin?.restart(computerId: cid)
    }

    func renameComputer(_ cid: String, to name: String) {
        backend.admin?.renameComputer(computerId: cid, to: name)
    }

    func setLook(_ cid: String, shape: String, color: String) {
        backend.admin?.setLook(computerId: cid, shape: shape, color: color)
    }

    func setSleepAfter(_ cid: String, _ value: String) {
        backend.admin?.setSleepAfter(computerId: cid, value)
    }

    // MARK: New computers (`capabilities.createComputer`)

    var requiresCreationOrganization: Bool { backend.provisioning?.requiresOrganization ?? false }

    func createComputer(_ intent: CreationIntent) async throws -> String {
        guard let provisioning = backend.provisioning else { throw MobileError.Configuration }
        guard signedIn, !signingOut else { throw CancellationError() }
        return try await provisioning.createComputer(intent)
    }

    /// Whether a new computer's size and region can be chosen.
    var choosesSizeAndRegion: Bool { backend.provisioning?.choosesSizeAndRegion ?? false }

    /// Set-up progress of a computer that is being created, when the backend knows it.
    func createProgress(_ cid: String) -> Double? {
        backend.provisioning?.createProgress(computerId: cid)
    }

    // MARK: Screens (`capabilities.liveScreen`)

    /// Starts (or rejoins) the live screen of a cloud computer. Opening a screen wakes a sleeping
    /// computer, so only call this when the user asked to see it.
    func attachScreen(_ target: MachineTarget) -> ScreenFeed? {
        guard signedIn, !signingOut, let service = backend.screen,
              directory.computer(target.id)?.target == target else { return nil }
        let feed = ensureScreen(target.id)
        feed.attach(service, target: target)
        return feed
    }
}
