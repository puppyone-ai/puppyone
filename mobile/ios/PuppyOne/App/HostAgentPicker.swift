import Foundation
import Observation

/// Keep the Host's picker alive while the person moves around one computer. The menu is
/// disposable; the draft's selection and its single subscription are not.
@MainActor @Observable
final class HostAgentPicker {
    private(set) var place: Place?
    private var registration: String?
    private(set) var agents = HostMenuRows()
    private(set) var error: String?
    private(set) var loading = false
    private(set) var needsSelection = false
    private(set) var choice: HostAgentChoice?
    @ObservationIgnored private var watch: Task<Void, Never>?

    deinit { watch?.cancel() }

    var picked: HostAgent? { agents.ready.first { $0.id == choice?.provider } }

    func matches(_ place: Place?, registration: String?) -> Bool {
        self.place == place && self.registration == registration
    }

    func choose(_ agent: HostAgent, _ model: AgentModelInfo? = nil, _ effort: String? = nil) {
        let mode = picked?.id == agent.id ? choice?.mode : nil
        choice = HostAgentChoice(provider: agent.id, model: model?.id, effort: effort ?? model?.defaultEffort, mode: mode)
        needsSelection = false
    }

    func setMode(_ mode: String?) { choice?.mode = mode }

    /// Stop remote work on leaving the computer. A previous result can still draw the
    /// menu on return, but a different account, registration or grant never inherits it.
    func stop(clear: Bool = false) {
        watch?.cancel()
        watch = nil
        loading = false
        if clear {
            place = nil
            registration = nil
            agents = HostMenuRows()
            choice = nil
            needsSelection = false
            error = nil
        }
    }

    func follow(at next: Place, registration: String?, refresh: Bool = false,
                open: () throws -> any HostAgentFeedProtocol) {
        let same = matches(next, registration: registration)
        if same && watch != nil && (!refresh || loading) { return }
        stop(clear: !same)
        place = next
        self.registration = registration
        error = nil
        loading = true
        do {
            let feed = try open()
            watch = Task { [weak self] in
                defer { feed.stopFollowing() }
                do {
                    try await withTaskCancellationHandler {
                        while let catalog = try await feed.nextAgents() {
                            guard !Task.isCancelled, let self else { return }
                            self.apply(catalog)
                        }
                    } onCancel: { feed.stopFollowing() }
                    if !Task.isCancelled { self?.fail(AppStore.ServiceUnavailable()) }
                } catch {
                    if !Task.isCancelled { self?.fail(error) }
                }
            }
        } catch { fail(error) }
    }

    private func apply(_ catalog: HostAgentCatalog) {
        agents = HostMenuRows(catalog.rows())
        let previous = choice
        choice = catalog.selection(previous: previous, allowDefault: !needsSelection)
        if previous != nil && choice == nil { needsSelection = true }
        loading = false
    }

    private func fail(_ reason: Error) {
        watch = nil
        loading = false
        if choice != nil { needsSelection = true }
        choice = nil
        agents = HostMenuRows()
        error = (reason as? MobileError)?.text ?? reason.localizedDescription
    }
}

/// Only runnable providers are choices. Keep explicit CLI authentication reports separate.
struct HostMenuRows {
    let ready: [HostAgent]
    let needsAuth: [String]

    init(_ rows: [HostAgent] = []) {
        ready = rows.filter { $0.state == .ready }
        needsAuth = rows.filter { $0.state == .signInRequired }.map(\.label)
    }
}

extension AppStore {
    func followAgents(_ picker: HostAgentPicker, at place: Place, refresh: Bool = false) {
        guard signedIn, !signingOut, let c = directory.computer(place.cid), c.isPersonalHost,
              c.canSend(in: place.folder) else {
            picker.stop(clear: true)
            return
        }
        picker.follow(at: place, registration: c.registration, refresh: refresh) {
            try agentFeed(at: place, refresh: refresh)
        }
    }
}
