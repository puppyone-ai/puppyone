import SwiftUI

struct HostAgentMenu: View {
    @Environment(AppStore.self) private var store
    @Environment(\.scenePhase) private var phase
    let place: Place
    let picker: HostAgentPicker

    var body: some View {
        let agents = picker.agents
        let picked = picker.picked
        let choice = picker.choice
        Menu {
            if picker.loading { Text("Checking Agents…") }
            else if let error = picker.error { Text(error) }
            else if agents.ready.isEmpty { Text("No Agents available here.") }
            else if picker.needsSelection { Text("Choose an available Agent again.") }
            ForEach(agents.ready, id: \.id) { agent in
                if agent.models.isEmpty {
                    Button { picker.choose(agent) } label: { agentLabel(agent) }
                } else {
                    Menu {
                        ForEach(agent.models, id: \.id) { model in
                            let active = picked?.id == agent.id && choice?.model == model.id
                            if model.efforts.isEmpty {
                                Button { picker.choose(agent, model) } label: { row(model.label, active: active) }
                            } else {
                                Menu(model.label) {
                                    ForEach(model.efforts, id: \.self) { effort in
                                        Button { picker.choose(agent, model, effort) } label: {
                                            row(effort, active: active && choice?.effort == effort)
                                        }
                                    }
                                }
                            }
                        }
                    } label: { agentLabel(agent) }
                }
            }
            if let picked, !picked.modes.isEmpty {
                Menu("Mode") {
                    Button { picker.setMode(nil) } label: { row("Default", active: choice?.mode == nil) }
                    ForEach(picked.modes, id: \.self) { mode in
                        Button { picker.setMode(mode) } label: { row(mode, active: choice?.mode == mode) }
                    }
                }
            }
            Divider()
            if !agents.needsAuth.isEmpty {
                Menu("Agent status") {
                    Text("The computer reports that these CLIs need sign-in: \(agents.needsAuth.joined(separator: ", "))")
                    Button("Check Again", systemImage: "arrow.clockwise", action: refresh)
                }
            }
            Button("Refresh Agents", systemImage: "arrow.clockwise", action: refresh)
        } label: {
            if let picked { AgentMark(kind: AgentKind(agentId: picked.id).mark(iconKey: picked.iconKey), size: 22) }
            else if picker.loading && agents.ready.isEmpty { Ring() }
            else { Image(systemName: picker.error == nil ? "person.crop.circle.badge.questionmark" : "exclamationmark.circle") }
        }
        .accessibilityLabel(picked?.label ?? picker.error ?? "Choose an Agent")
        .accessibilityIdentifier("agent-menu")
        .onAppear { store.followAgents(picker, at: place) }
        .onChange(of: phase) { _, phase in
            if phase == .background { picker.stop() }
            if phase == .active { store.followAgents(picker, at: place) }
        }
    }

    private func refresh() { store.followAgents(picker, at: place, refresh: true) }

    @ViewBuilder private func row(_ label: String, active: Bool) -> some View {
        if active { Label(label, systemImage: "checkmark") } else { Text(label) }
    }

    @ViewBuilder private func agentLabel(_ agent: HostAgent) -> some View {
        let mark = AgentKind(agentId: agent.id).mark(iconKey: agent.iconKey)
        if mark.hasAsset { Label(agent.label, image: mark.asset) }
        else { row(agent.label, active: picker.picked?.id == agent.id) }
    }
}
