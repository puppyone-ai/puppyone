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
        // Invalidate saved histories (including a paused approval reader).
        // Only a settled live feed may be replaced; never replay a send.
        if syncsRemoteHistory {
            for id in Array(open.keys) {
                guard let chat = directory.chat(id), chat.st == .done || chat.st == .working || chat.st == .approval,
                      chat.sessionId != nil || !id.hasPrefix("new-") else { continue }
                if (open[id] as? any ChatSelection)?.refreshHistory() != true, chat.st == .done, chat.error == nil {
                    reopenChat(id)
                }
            }
        }
        for c in directory.computers {
            backend.directory.loadSessions(computerId: c.id)
        }
    }

    func cancelSignIn() {
        signInURL = nil
        backend.account.cancelSignIn()
    }

    func openFiles(_ cid: String, again: Bool = false) {
        if let files = backend.files {
            filesState[cid] = files.openFiles(computerId: cid, again: again)
        }
    }

    func agents(on cid: String?) -> [AgentKind] {
        backend.chats.availableAgents(on: cid, cached: cid.flatMap { agentsInfo(for: $0) })
    }

    func agentsInfo(for cid: String) -> ComputerAgentsInfo? {
        computerAgents[cid] ?? backend.agents?.agentsInfo(
            computerId: cid,
            computerName: directory.computer(cid)?.name ?? "Cloud Computer"
        )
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

    func signOut() {
        guard !signingOut else { return }
        signingOut = true
        pushRevision += 1
        let revision = pushRevision
        pushReady = false
        ActivityTokens.reset()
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

    var requiresCreationOrganization: Bool { !(backend is SampleBackend) }

    /// Makes a new cloud computer and returns its id. `operation` stays the same across retries of one tap.
    func createComputer(name: String, shape: String, color: String, size: String, region: String,
                        organizationId: String?,
                        operation: String) async throws -> String {
        guard let provisioning = backend.provisioning else { throw MobileError.Configuration }
        return try await provisioning.createComputer(name: name, shape: shape, color: color, size: size,
                                                     region: region, organizationId: organizationId, operation: operation)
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
    func attachScreen(_ cid: String) {
        guard let service = backend.screen else { return }
        ensureScreen(cid).attach(service)
    }
}
