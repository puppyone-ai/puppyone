import Foundation
import Observation

/// A directory identity includes the device, registration and specific
/// agent grant. A label or an unchanged folder ID never restores a choice.
struct AgentLocation: Hashable {
    let computer: String
    let target: MachineTarget?
    let registration: String?
    let folder: String
    let admission: String

    init?(_ computer: Computer?, folder: String?) {
        guard let computer, let folder, computer.isPersonalComputer, computer.canSend(in: folder),
              let admission = computer.chatAdmission(in: folder) else { return nil }
        self.computer = computer.id
        self.target = computer.target
        self.registration = computer.registration
        self.folder = folder
        self.admission = admission
    }
}

/// Keep the Host's picker alive while the person moves around one computer. The menu is
/// disposable; the draft's selection and its single subscription are not.
@MainActor @Observable
final class ServerAgentPicker {
    private var location: AgentLocation?
    private(set) var agents = ServerMenuRows()
    private(set) var error: String?
    private(set) var loading = false
    private var draft = ServerDraft(choice: nil, needsSelection: false)
    var needsSelection: Bool { draft.needsSelection }
    var choice: ServerAgentChoice? { picked == nil ? nil : draft.choice }
    @ObservationIgnored private var watch: Task<Void, Never>?

    deinit { watch?.cancel() }

    var picked: ServerAgent? { agents.ready.first { $0.id == draft.choice?.provider } }
    var modelLabel: String? { picked?.models.first { $0.id == choice?.model }?.label }

    func matches(_ current: AgentLocation?) -> Bool {
        current != nil && current == location
    }

    func choose(_ agent: ServerAgent, _ model: AgentModelInfo? = nil, _ effort: String? = nil) {
        guard agents.ready.contains(agent) else { return }
        let model = model ?? agent.models.first(where: \.isDefault) ?? agent.models.first
        let mode = picked?.id == agent.id ? choice?.mode : nil
        let choice = ServerAgentChoice(provider: agent.id, model: model?.id, effort: effort ?? model?.defaultEffort, mode: mode)
        draft = ServerDraft(choice: choice, needsSelection: false)
    }

    func setMode(_ mode: String?) {
        guard let picked, mode.map(picked.modes.contains) ?? true else { return }
        draft.choice?.mode = mode
    }

    /// Stop remote work on leaving the computer. A previous result can still draw the
    /// menu on return, but a different account, registration or grant never inherits it.
    func stop(clear: Bool = false) {
        watch?.cancel()
        watch = nil
        loading = false
        if clear {
            location = nil
            agents = ServerMenuRows()
            draft = ServerDraft(choice: nil, needsSelection: false)
            error = nil
        }
    }

    func follow(at next: AgentLocation, refresh: Bool = false,
                open: () throws -> any ServerAgentFeedProtocol) {
        let same = matches(next)
        if same && watch != nil && (!refresh || loading) { return }
        stop(clear: !same)
        location = next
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
        draft = catalog.reconcile(draft: draft, preference: .preferModel)
        loading = false
    }

    private func fail(_ reason: Error) {
        watch = nil
        loading = false
        // Hide the old choice until Rust verifies it against the next catalog.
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
        guard signedIn, !signingOut, !chat.teammate, chat.st == .done,
              let computer = directory.computer(chat.c), computer.isPersonalComputer, computer.canSend(in: chat.f),
              chat.admission == computer.chatAdmission(in: chat.f),
              picker.matches(AgentLocation(computer, folder: chat.f)),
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

    func agentLocation(at place: Place?) -> AgentLocation? {
        guard let place, signedIn, !signingOut else { return nil }
        return AgentLocation(directory.computer(place.cid), folder: place.folder)
    }

    func followAgents(_ picker: ServerAgentPicker, at place: Place, refresh: Bool = false) {
        guard let location = agentLocation(at: place), let source = backend as? any ServerAgentDirectory else {
            picker.stop(clear: true)
            return
        }
        picker.follow(at: location, refresh: refresh) {
            try source.agentFeed(at: location, refresh: refresh)
        }
    }
}
