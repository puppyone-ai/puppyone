import Foundation
import Observation

/// Keep the Host's picker alive while the person moves around one computer. The menu is
/// disposable; the draft's selection and its single subscription are not.
@MainActor @Observable
final class ServerAgentPicker {
    private(set) var place: Place?
    private var registration: String?
    private(set) var agents = ServerMenuRows()
    private(set) var error: String?
    private(set) var loading = false
    private(set) var needsSelection = false
    private(set) var choice: ServerAgentChoice?
    private var explicitChoice = false
    @ObservationIgnored private var watch: Task<Void, Never>?

    deinit { watch?.cancel() }

    var picked: ServerAgent? { agents.ready.first { $0.id == choice?.provider } }
    var modelLabel: String? { picked?.models.first { $0.id == choice?.model }?.label }

    func matches(_ place: Place?, registration: String?) -> Bool {
        self.place == place && self.registration == registration
    }

    func choose(_ agent: ServerAgent, _ model: AgentModelInfo? = nil, _ effort: String? = nil) {
        let model = model ?? agent.models.first(where: \.isDefault) ?? agent.models.first
        let mode = picked?.id == agent.id ? choice?.mode : nil
        choice = ServerAgentChoice(provider: agent.id, model: model?.id, effort: effort ?? model?.defaultEffort, mode: mode)
        explicitChoice = true
        needsSelection = false
    }

    func setMode(_ mode: String?) {
        choice?.mode = mode
        explicitChoice = true
    }

    /// Stop remote work on leaving the computer. A previous result can still draw the
    /// menu on return, but a different account, registration or grant never inherits it.
    func stop(clear: Bool = false) {
        watch?.cancel()
        watch = nil
        loading = false
        if clear {
            place = nil
            registration = nil
            agents = ServerMenuRows()
            choice = nil
            explicitChoice = false
            needsSelection = false
            error = nil
        }
    }

    func follow(at next: Place, registration: String?, refresh: Bool = false,
                open: () throws -> any ServerAgentFeedProtocol) {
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

    private func apply(_ catalog: ServerAgentCatalog) {
        agents = ServerMenuRows(catalog.rows())
        choice = catalog.selection(previous: choice, allowDefault: false)
        if choice == nil && !explicitChoice { choice = catalog.draftDefault() }
        needsSelection = explicitChoice && choice == nil
        loading = false
    }

    private func fail(_ reason: Error) {
        watch = nil
        loading = false
        needsSelection = explicitChoice
        choice = nil
        agents = ServerMenuRows()
        error = (reason as? MobileError)?.text ?? reason.localizedDescription
    }
}

/// Only runnable providers are choices. Keep explicit CLI authentication reports separate.
struct ServerMenuRows {
    let ready: [ServerAgent]
    let needsAuth: [String]

    init(_ rows: [ServerAgent] = []) {
        ready = rows.filter { $0.state == .ready }
        needsAuth = rows.filter { $0.state == .signInRequired }.map(\.label)
    }
}

extension AppStore {
    func chooseServerModel(_ chat: ChatModel, from picker: ServerAgentPicker, model: AgentModelInfo, effort: String?) -> Bool {
        let place = Place(cid: chat.c, folder: chat.f)
        guard signedIn, !signingOut, !chat.teammate, chat.st == .done,
              let computer = directory.computer(chat.c), computer.isPersonalComputer, computer.canSend(in: chat.f),
              picker.matches(place, registration: computer.registration),
              let agent = picker.agents.ready.first(where: { $0.id == chat.a }),
              let current = agent.models.first(where: { $0.id == model.id }),
              effort.map(current.efforts.contains) ?? true,
              let selection = workspaces[chat.c]?.chats.open[chat.id] as? any ChatSelection,
              selection.choose(cliId: chat.a, model: current.id, effort: effort) else { return false }
        chat.model = current.id
        chat.replyModelLabel = current.label
        chat.effort = effort
        return true
    }

    func followAgents(_ picker: ServerAgentPicker, at place: Place, refresh: Bool = false) {
        guard signedIn, !signingOut, let c = directory.computer(place.cid), c.isPersonalComputer,
              c.canSend(in: place.folder) else {
            picker.stop(clear: true)
            return
        }
        picker.follow(at: place, registration: c.registration, refresh: refresh) {
            try agentFeed(at: place, refresh: refresh)
        }
    }
}
