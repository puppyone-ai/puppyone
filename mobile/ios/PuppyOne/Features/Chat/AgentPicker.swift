import SwiftUI

/// Who works on the chat and how, as the chat board draws it (frame 12): the Agents as rows with the chosen one
/// on the control fill, the model as one segmented row, the reasoning as bars. Picking applies at once; the sheet
/// goes with a swipe. Below: signing the Agent out, and asking before commands.
struct AgentPicker: View {
    @Environment(AppStore.self) private var store
    var chatId: String

    var body: some View {
        @Bindable var preferences = store.preferences
        let ch = store.directory.chat(chatId)
        let cid = ch?.c
        let info = cid.flatMap { store.agentsInfo(for: $0) }
        let cli = ch.flatMap { ch in ch.agent == .puppy ? nil : info?.clis.first { $0.id == ch.a } }
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                if let cid, let status = info?.status, ch?.agent != .puppy {
                    AgentSetupCard(computerId: cid, status: status).padding(.bottom, 12)
                }
                SheetLabel("Agent")
                ForEach(agentChoices(ch, cid, info), id: \.id) { choice in
                    AgentRow(choice: choice)
                }
                if let ch {
                    let models = modelChoices(ch, cli)
                    if models.count > 1 {
                        Divider().overlay(PO.divider).padding(.vertical, 10)
                        SheetLabel("Model")
                        ModelSwitch(options: models, selected: selectedModel(ch, cli)) { id in pickModel(ch, cli, id) }
                    }
                    if let cli, let model = activeModel(ch, cli), !model.efforts.isEmpty {
                        SheetLabel("Reasoning").padding(.top, 8)
                        EffortBars(efforts: model.efforts,
                                   selected: ch.effort ?? cli.selectedEffort ?? model.defaultEffort) { eff in
                            store.setAgent(chatId, ch.agent, model: model.id, effort: eff)
                        }
                    }
                    if let cid, let cli, cli.loggedIn {
                        Button(role: .destructive) { store.logoutCli(cid, cliId: cli.id) } label: {
                            Text("Sign out \(cli.label)").font(PO.text).foregroundStyle(PO.danger)
                                .frame(height: 44).padding(.horizontal, 16)
                        }
                        .buttonStyle(.plain)
                        .padding(.top, 6)
                    }
                }
                Divider().overlay(PO.divider).padding(.vertical, 10)
                Toggle(isOn: $preferences.askBeforeCommands) {
                    Text("Ask before running commands").font(PO.text).foregroundStyle(PO.ink)
                }
                .padding(.horizontal, 16).frame(minHeight: 44)
                Text("Commands that change things outside the folder (push, delete, install) wait for you.")
                    .font(.system(size: 13)).foregroundStyle(PO.subtle)
                    .padding(.horizontal, 16).padding(.top, 2)
            }
            .padding(.horizontal, 8).padding(.top, 22).padding(.bottom, 24)
        }
        .scrollBounceBehavior(.basedOnSize)
        .presentationBackground(PO.sheet)
        .presentationDragIndicator(.visible)
        .onAppear { if let cid { store.probeAgents(cid) } }
    }

    // MARK: what there is to pick

    private func agentChoices(_ ch: ChatModel?, _ cid: String?, _ info: ComputerAgentsInfo?) -> [AgentChoice] {
        if !store.capabilities.personalAgents {
            return store.agents(on: cid).map { k in
                AgentChoice(id: k.rawValue, kind: k, name: k.name, note: nil, chosen: ch?.agent == k) {
                    store.setAgent(chatId, k, model: k.models.first)
                }
            }
        }
        var all = [AgentChoice(id: "puppy", kind: .puppy, name: AgentKind.puppy.name, note: nil, chosen: ch?.agent == .puppy) {
            store.setAgent(chatId, .puppy, model: nil, effort: nil)
        }]
        if let info, !info.unsupported {
            all += info.clis.map { cli in
                let kind = AgentKind(agentId: cli.id)
                return AgentChoice(id: cli.id, kind: kind, name: cli.label,
                                   note: cli.loggedIn ? nil : String(localized: "Sign in required"),
                                   chosen: ch?.agent == kind) {
                    store.setAgent(chatId, kind, model: cli.selectedModel, effort: cli.selectedEffort)
                }
            }
        }
        return all
    }

    private func modelChoices(_ ch: ChatModel, _ cli: CliAgentInfo?) -> [ModelSwitch.Option] {
        if !store.capabilities.personalAgents { return ch.agent.models.map { .init(id: $0, label: $0) } }
        guard let cli, cli.loggedIn else { return [] }
        return cli.models.map { .init(id: $0.id, label: $0.label) }
    }

    private func selectedModel(_ ch: ChatModel, _ cli: CliAgentInfo?) -> String? {
        if !store.capabilities.personalAgents { return ch.model ?? ch.agent.models.first }
        return ch.model ?? cli?.selectedModel
    }

    private func activeModel(_ ch: ChatModel, _ cli: CliAgentInfo) -> AgentModelInfo? {
        cli.models.first { $0.id == (ch.model ?? cli.selectedModel) }
    }

    private func pickModel(_ ch: ChatModel, _ cli: CliAgentInfo?, _ id: String) {
        if let cli, let m = cli.models.first(where: { $0.id == id }) {
            store.setAgent(chatId, ch.agent, model: id, effort: ch.effort ?? m.defaultEffort)
        } else {
            store.setAgent(chatId, ch.agent, model: id)
        }
    }
}

/// The small label over a group in a sheet.
private struct SheetLabel: View {
    var text: LocalizedStringKey
    init(_ text: LocalizedStringKey) { self.text = text }
    var body: some View {
        Text(text).font(PO.text).foregroundStyle(PO.muted)
            .padding(.horizontal, 16).padding(.top, 2).padding(.bottom, 6)
    }
}

private struct AgentChoice {
    var id: String
    var kind: AgentKind
    var name: String
    var note: String?
    var chosen: Bool
    var pick: () -> Void
}

/// One Agent: its mark, its name, and a check on the chosen one (which sits on the control fill).
private struct AgentRow: View {
    var choice: AgentChoice
    var body: some View {
        Button(action: choice.pick) {
            HStack(spacing: 14) {
                AgentMark(kind: choice.kind, size: 28)
                VStack(alignment: .leading, spacing: 1) {
                    Text(choice.name).font(PO.text).foregroundStyle(PO.ink)
                    if let note = choice.note { Text(note).font(.system(size: 13)).foregroundStyle(PO.subtle) }
                }
                Spacer(minLength: 8)
                if choice.chosen {
                    Image(systemName: "checkmark").font(.system(size: 15, weight: .semibold)).foregroundStyle(PO.ink)
                }
            }
            .padding(.horizontal, 16)
            .frame(height: 56)
            .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(choice.chosen ? PO.control : .clear))
            .contentShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(choice.chosen ? .isSelected : [])
        .accessibilityIdentifier("agent-\(choice.id)")
    }
}

/// The model: one segmented row when the names are few and short, otherwise one row each.
struct ModelSwitch: View {
    struct Option: Hashable {
        var id: String
        var label: String
    }

    var options: [Option]
    var selected: String?
    var pick: (String) -> Void

    var body: some View {
        if options.count <= 3, options.allSatisfy({ $0.label.count <= 12 }) {
            HStack(spacing: 4) {
                ForEach(options, id: \.self) { o in
                    let on = o.id == selected
                    Button { pick(o.id) } label: {
                        Text(o.label).font(on ? PO.label : PO.text).foregroundStyle(on ? PO.ink : PO.muted)
                            .lineLimit(1).minimumScaleFactor(0.8)
                            .frame(maxWidth: .infinity, minHeight: 36)
                            .background {
                                if on {
                                    RoundedRectangle(cornerRadius: 9, style: .continuous).fill(PO.segment)
                                        .shadow(color: .black.opacity(0.1), radius: 1.5, y: 1)
                                }
                            }
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(on ? .isSelected : [])
                }
            }
            .padding(4)
            .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(PO.control))
            .padding(.horizontal, 16)
            .animation(.snappy(duration: 0.2), value: selected)
        } else {
            VStack(spacing: 0) {
                ForEach(options, id: \.self) { o in
                    Button { pick(o.id) } label: {
                        HStack {
                            Text(o.label).font(PO.text).foregroundStyle(PO.ink).lineLimit(1)
                            Spacer(minLength: 8)
                            if o.id == selected {
                                Image(systemName: "checkmark").font(.system(size: 15, weight: .semibold))
                                    .foregroundStyle(PO.ink)
                            }
                        }
                        .padding(.horizontal, 16).frame(height: 46).contentShape(Rectangle())
                    }
                    .buttonStyle(FlatRowStyle())
                    .accessibilityAddTraits(o.id == selected ? .isSelected : [])
                }
            }
        }
    }
}

/// How hard it thinks: one bar per level, filled up to the chosen one, its name on the right.
struct EffortBars: View {
    var efforts: [String]
    var selected: String?
    var pick: (String) -> Void

    var body: some View {
        let at = selected.flatMap { efforts.firstIndex(of: $0) } ?? -1
        HStack(spacing: 12) {
            HStack(spacing: 4) {
                ForEach(Array(efforts.enumerated()), id: \.offset) { i, eff in
                    Button { pick(eff) } label: {
                        Capsule().fill(i <= at ? PO.ink : PO.control).frame(height: 6)
                            .frame(maxWidth: .infinity, minHeight: 32).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
            Text(selected.map(Self.name) ?? "").font(PO.text).foregroundStyle(PO.ink)
                .frame(width: 86, alignment: .trailing)
        }
        .padding(.horizontal, 16)
        .animation(.snappy(duration: 0.2), value: at)
        .accessibilityElement()
        .accessibilityLabel("Reasoning")
        .accessibilityValue(selected.map(Self.name) ?? "")
        .accessibilityAdjustableAction { direction in
            let next = direction == .increment ? min(at + 1, efforts.count - 1) : max(at - 1, 0)
            if efforts.indices.contains(next) { pick(efforts[next]) }
        }
    }

    /// "xhigh" → "Extra High"; the rest as they are, capitalised.
    static func name(_ effort: String) -> String {
        switch effort.lowercased() {
        case "xhigh": String(localized: "Extra High")
        case "minimal": String(localized: "Minimal")
        default: effort.capitalized
        }
    }
}
