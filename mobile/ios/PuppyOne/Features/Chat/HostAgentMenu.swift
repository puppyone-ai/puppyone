import SwiftUI

/// Only shorten the composer's hint. The picker and the Host retain the full label and ID.
func chatModelHint(_ label: String) -> String {
    let parts = label.split(separator: "/", omittingEmptySubsequences: false)
    guard parts.count == 2, !parts[0].isEmpty,
          parts[1].lowercased().hasPrefix(parts[0].lowercased() + "-") else { return label }
    return String(parts[1])
}

/// Normalize transparent margins in the source marks without changing shared assets.
struct ChatAgentMark: View {
    let kind: AgentKind
    var size: CGFloat = 22

    private var scale: CGFloat {
        switch kind.asset {
        case "agent-pi": 1.5
        case "agent-puppy": 1.4
        default: 1
        }
    }

    var body: some View {
        AgentMark(kind: kind, size: size * scale)
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

private extension HostAgent {
    var mark: AgentKind { AgentKind(agentId: id).mark(iconKey: iconKey) }
}

struct HostAgentMenu: View {
    @Environment(AppStore.self) private var store
    @Environment(\.scenePhase) private var phase
    @State private var showing = false
    let place: Place
    let picker: HostAgentPicker

    var body: some View {
        Button { showing = true } label: {
            if let picked = picker.picked {
                ChatAgentMark(kind: picked.mark)
            } else if picker.loading {
                Ring()
            } else {
                Image(systemName: "slider.horizontal.3").foregroundStyle(PO.muted)
            }
        }
        .accessibilityLabel("Switch model")
        .accessibilityValue([picker.picked?.label, picker.modelLabel].compactMap { $0 }.joined(separator: ", "))
        .accessibilityIdentifier("agent-menu")
        .sheet(isPresented: $showing) {
            HostModelSheet(place: place, picker: picker, chat: nil)
        }
        .onAppear { store.followAgents(picker, at: place) }
        .onChange(of: phase) { _, phase in
            if phase == .background { picker.stop() }
            if phase == .active { store.followAgents(picker, at: place) }
        }
    }
}

/// Reuse a matching draft's catalog, never its selection. Opening a chat from a
/// different folder must not rebind the draft or replace its subscription.
struct HostReplyPicker: View {
    @Environment(AppStore.self) private var store
    @Environment(\.scenePhase) private var phase
    @State private var local = HostAgentPicker()
    let chat: ChatModel
    let registration: String?

    var body: some View {
        let place = Place(cid: chat.c, folder: chat.f)
        let draft = store.workspace(chat.c).chats.draft.picker
        let picker = draft.matches(place, registration: registration) ? draft : local
        HostModelSheet(place: place, picker: picker, chat: chat)
            .onAppear { store.followAgents(picker, at: place) }
            .onChange(of: phase) { _, phase in
                if phase == .background { picker.stop() }
                if phase == .active { store.followAgents(picker, at: place) }
            }
            .onDisappear { local.stop(clear: true) }
    }
}

struct HostModelSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var failed = false
    let place: Place
    let picker: HostAgentPicker
    let chat: ChatModel?

    private var active: HostAgent? {
        if let chat { return picker.agents.ready.first { $0.id == chat.a } }
        return picker.picked
    }

    private var locked: Bool {
        guard let chat else { return false }
        return chat.teammate || chat.st != .done
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                if let error = picker.error {
                    note(error)
                } else if picker.loading && picker.agents.ready.isEmpty {
                    ProgressView("Checking models…").frame(maxWidth: .infinity, minHeight: 100)
                } else if let chat {
                    if let active {
                        HStack(spacing: 14) {
                            ChatAgentMark(kind: active.mark)
                            Text(active.label).font(PO.label).foregroundStyle(PO.ink)
                        }
                        .padding(.horizontal, 16).frame(minHeight: 48)
                        if locked {
                            note(chat.teammate ? "This chat is read-only." : "Switch models when this turn finishes.")
                        }
                    } else {
                        note("\(chat.agent.name) is unavailable for this chat.")
                    }
                } else if picker.agents.ready.isEmpty {
                    note("No Agents available here.")
                } else {
                    SheetLabel("Agent")
                    ForEach(picker.agents.ready, id: \.id) { agent in
                        AgentRow(choice: AgentChoice(id: agent.id, kind: agent.mark, name: agent.label,
                                                     chosen: active?.id == agent.id) {
                            if active?.id != agent.id { picker.choose(agent) }
                        })
                    }
                }
                if let active {
                    Divider().overlay(PO.divider).padding(.vertical, 10)
                    controls(active).disabled(locked)
                }
                if !picker.agents.needsAuth.isEmpty {
                    note("Sign in on the computer: \(picker.agents.needsAuth.joined(separator: ", "))")
                }
            }
            .padding(.horizontal, 8).padding(.bottom, 24)
        }
        .safeAreaInset(edge: .top) {
            HStack {
                Button { store.followAgents(picker, at: place, refresh: true) } label: {
                    Image(systemName: "arrow.clockwise").frame(width: 44, height: 44)
                }
                .accessibilityLabel("Refresh Agents")
                .disabled(picker.loading)
                Spacer()
                Button("Done") { dismiss() }.frame(minHeight: 44)
            }
            .font(PO.label).foregroundStyle(PO.ink)
            .padding(.leading, 12).padding(.trailing, 22).padding(.top, 12)
            .background(PO.sheet)
        }
        .scrollBounceBehavior(.basedOnSize)
        .presentationBackground(PO.sheet)
        .presentationDragIndicator(.visible)
        .presentationDetents(chat == nil ? [.large] : [.medium, .large])
        .alert("Couldn’t switch models", isPresented: $failed) {
            Button("OK", role: .cancel) {}
        } message: { Text("Check the connection and refresh the available models.") }
    }

    @ViewBuilder private func controls(_ agent: HostAgent) -> some View {
        let selected = chat == nil ? picker.choice?.model : chat?.model
        let model = agent.models.first { $0.id == selected }
        SheetLabel("Model")
        if agent.models.isEmpty {
            note("This Agent manages its own model.")
        } else {
            ModelSwitch(options: agent.models.map { .init(id: $0.id, label: $0.label) }, selected: selected) { id in
                guard let next = agent.models.first(where: { $0.id == id }), id != selected else { return }
                pick(agent, next, next.defaultEffort)
            }
            if let model, !model.efforts.isEmpty {
                let effort = chat == nil ? picker.choice?.effort : chat?.effort
                SheetLabel("Reasoning").padding(.top, 12)
                EffortBars(efforts: model.efforts, selected: effort ?? model.defaultEffort) { level in
                    pick(agent, model, level)
                }
            }
        }
        if chat == nil && !agent.modes.isEmpty {
            SheetLabel("Mode").padding(.top, 12)
            Picker("Mode", selection: Binding(get: { picker.choice?.mode }, set: { picker.setMode($0) })) {
                Text("Default").tag(String?.none)
                ForEach(agent.modes, id: \.self) { Text($0).tag(Optional($0)) }
            }
            .pickerStyle(.menu).padding(.horizontal, 8)
        }
    }

    private func note(_ text: String) -> some View {
        Text(text).font(PO.note).foregroundStyle(PO.muted).padding(.horizontal, 16).padding(.vertical, 10)
    }

    private func pick(_ agent: HostAgent, _ model: AgentModelInfo, _ effort: String?) {
        if let chat {
            failed = !store.chooseHostModel(chat, from: picker, model: model, effort: effort)
        } else {
            picker.choose(agent, model, effort)
        }
    }
}
