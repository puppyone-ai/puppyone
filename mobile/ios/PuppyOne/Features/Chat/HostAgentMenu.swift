import SwiftUI

/// A selection belongs to one computer and one grant. Keep the actual Host IDs,
/// even for an Agent this version of the app has never seen before.
struct HostPick {
    let place: Place
    let registration: String?
    let label: String
    var selection: HostAgentChoice
}

struct HostAgentMenu: View {
    @Environment(AppStore.self) private var store
    let place: Place
    let registration: String?
    @Binding var choice: HostPick?
    @State private var agents: [HostAgent] = []
    @State private var error: String?
    @State private var loading = true
    @State private var refresh = 0
    @State private var needsSelection = false

    private var picked: HostAgent? {
        guard let choice, choice.place == place, choice.registration == registration else { return nil }
        return agents.first { $0.id == choice.selection.provider && $0.state == .ready }
    }

    var body: some View {
        Menu {
            if loading { Text("Checking Agents…") }
            else if let error { Text(error) }
            else if agents.isEmpty { Text("No Agents reported by this computer.") }
            else if needsSelection { Text("Choose an available Agent again.") }
            ForEach(agents, id: \.id) { agent in
                if agent.state != .ready {
                    Button("\(agent.label) · \(status(agent.state))") {}.disabled(true)
                } else if agent.models.isEmpty {
                    Button { select(agent) } label: { row(agent.label, active: picked?.id == agent.id) }
                } else {
                    Menu(agent.label) {
                        ForEach(agent.models, id: \.id) { model in
                            let active = picked?.id == agent.id && choice?.selection.model == model.id
                            if model.efforts.isEmpty {
                                Button { select(agent, model) } label: { row(model.label, active: active) }
                            } else {
                                Menu(model.label) {
                                    ForEach(model.efforts, id: \.self) { effort in
                                        Button { select(agent, model, effort) } label: {
                                            row(effort, active: active && choice?.selection.effort == effort)
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if let picked, !picked.modes.isEmpty {
                Menu("Mode") {
                    Button { choice?.selection.mode = nil } label: { row("Default", active: choice?.selection.mode == nil) }
                    ForEach(picked.modes, id: \.self) { mode in
                        Button { choice?.selection.mode = mode } label: { row(mode, active: choice?.selection.mode == mode) }
                    }
                }
            }
            Divider()
            Button("Refresh Agents", systemImage: "arrow.clockwise") { refresh += 1 }
        } label: {
            if loading { Ring() }
            else if let picked { AgentMark(kind: AgentKind(agentId: picked.iconKey ?? picked.id), size: 22) }
            else { Image(systemName: error == nil ? "person.crop.circle.badge.questionmark" : "exclamationmark.circle") }
        }
        .accessibilityLabel(picked?.label ?? error ?? "Choose an Agent")
        .accessibilityIdentifier("agent-menu")
        .task(id: refresh) { await follow() }
    }

    @ViewBuilder private func row(_ label: String, active: Bool) -> some View {
        if active { Label(label, systemImage: "checkmark") } else { Text(label) }
    }

    private func status(_ state: HostAgentState) -> String {
        switch state {
        case .signInRequired: "Sign in on computer"
        case .notInstalled: "Not installed"
        case .detected: "Not verified"
        default: "Unavailable"
        }
    }

    private func select(_ agent: HostAgent, _ model: AgentModelInfo? = nil, _ effort: String? = nil) {
        let mode = picked?.id == agent.id ? choice?.selection.mode : nil
        let selection = HostAgentChoice(provider: agent.id, model: model?.id, effort: effort ?? model?.defaultEffort, mode: mode)
        choice = HostPick(place: place, registration: registration, label: agent.label, selection: selection)
        needsSelection = false
    }

    private func follow() async {
        loading = true
        error = nil
        do {
            let feed = try store.agentFeed(at: place, refresh: refresh > 0)
            defer { feed.stopFollowing() }
            try await withTaskCancellationHandler {
                while let catalog = try await feed.nextAgents() {
                    try Task.checkCancellation()
                    let previous = choice?.place == place && choice?.registration == registration ? choice?.selection : nil
                    agents = catalog.rows()
                    loading = false
                    if let next = catalog.selection(previous: previous, allowDefault: !needsSelection),
                       let row = agents.first(where: { $0.id == next.provider }) {
                        choice = HostPick(place: place, registration: registration, label: row.label, selection: next)
                    } else {
                        if previous != nil { needsSelection = true }
                        choice = nil
                    }
                }
            } onCancel: { feed.stopFollowing() }
        } catch {
            guard !Task.isCancelled else { return }
            if choice?.place == place { needsSelection = true }
            choice = nil
            agents = []
            loading = false
            self.error = (error as? MobileError)?.text ?? error.localizedDescription
        }
    }
}
