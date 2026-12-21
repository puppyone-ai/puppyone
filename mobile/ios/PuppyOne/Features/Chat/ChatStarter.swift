import SwiftUI

/// The composer that starts a chat at a place: what to say, which Agent (Hosted Puppyone Agent or a Personal
/// BYO CLI + model + effort), and send. The new-chat sheet puts it under its place list; a computer's page
/// puts it at the bottom, already pointed at that computer, so there is no "where does it run" step.
struct ChatStarter: View {
    @Environment(AppStore.self) private var store
    @Environment(\.dynamicTypeSize) private var typeSize
    var place: Place?
    /// Show the computer and folder in the composer (the sheet does; a computer's page already says it).
    var showPlace = true
    var placeholder: String?
    var initialText = ""
    var demoOpenAgentMenu = false
    /// The computer's draft outlives its tabs. The standalone sheet has its own picker.
    var draft: ComputerDraft?
    /// Something to put in the box (a suggestion tapped on an empty computer); taken and cleared.
    var prefill: Binding<String?>?
    var sent: (String) -> Void
    @State private var sheetPicker = HostAgentPicker()
    @State private var sendError: String?
    private var picker: HostAgentPicker { draft?.picker ?? sheetPicker }
    private var registration: String? { place.flatMap { store.directory.computer($0.cid)?.registration } }
    private var currentPick: HostAgentChoice? {
        picker.matches(place, registration: registration) ? picker.choice : nil
    }
    @State private var agent: AgentKind = .puppy
    private var personal: Bool {
        place.flatMap { store.directory.computer($0.cid) }?.isPersonalHost == true
    }
    @State private var model: String?
    @State private var effort: String?
    @State private var localText = ""
    private var input: Binding<String> {
        guard let draft else { return $localText }
        return Bindable(draft).chat
    }
    private var text: String {
        get { input.wrappedValue }
        nonmutating set { input.wrappedValue = newValue }
    }
    @FocusState private var typing: Bool

    var body: some View {
        VStack(spacing: 8) {
            #if DEBUG
            if demoOpenAgentMenu, let info = agentsInfo, !info.unsupported,
               info.clis.contains(where: { !$0.models.isEmpty }) {
                demoExpandedAgentMenu(info)
            }
            #endif
            if !personal, let cid = place?.cid, agent != .puppy, let status = agentsInfo?.status {
                AgentSetupCard(computerId: cid, status: status)
                    .padding(.horizontal, 12)
            }
            if let sendError { Text(sendError).font(PO.note).foregroundStyle(PO.danger) }
            composer
        }
        .onAppear {
            if text.isEmpty { text = initialText }
            typing = draft == nil && !text.isEmpty
        }
        .onChange(of: place, initial: true) { _, _ in
            sendError = nil
            if !personal {
                sheetPicker.stop(clear: true)
                pickAgentForPlace()
            }
        }
        .onDisappear { sheetPicker.stop() }
        .onChange(of: prefill?.wrappedValue) { _, next in
            guard let next else { return }
            text = next
            typing = true
            prefill?.wrappedValue = nil
        }
    }

    /// The Agent this computer last used (core remembers it per computer).
    private func pickAgentForPlace() {
        guard let cid = place?.cid else { return }
        if store.capabilities.personalAgents {
            store.probeAgents(cid)
            if let info = store.agentsInfo(for: cid), let sel = info.selectedCli {
                agent = AgentKind(agentId: sel)
                let cli = info.clis.first { $0.id == sel }
                model = cli?.selectedModel
                effort = cli?.selectedEffort
            } else {
                agent = .puppy
                model = nil
                effort = nil
            }
        } else if !store.agents(on: cid).contains(agent) {
            agent = store.agents(on: cid).first ?? .puppy
        }
    }

    private var agentsInfo: ComputerAgentsInfo? {
        guard let cid = place?.cid else { return nil }
        return store.agentsInfo(for: cid)
    }

    private var selectedCliInfo: CliAgentInfo? {
        guard agent != .puppy else { return nil }
        return agentsInfo?.clis.first { $0.id == agent.rawValue }
    }

    #if DEBUG
    /// Debug-only expanded popover rendering the exact core `ComputerAgentsInfo`
    /// CLIs and models so `-PuppyOneByoDemo menu` can show the menu without tapping.
    private func demoExpandedAgentMenu(_ info: ComputerAgentsInfo) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Button {
                agent = .puppy
                model = nil
                effort = nil
                if let cid = place?.cid { store.selectPersonalAgent(cid, cliId: nil, model: nil, effort: nil) }
            } label: {
                HStack(spacing: 10) {
                    AgentMark(kind: .puppy, size: 18)
                    Text(AgentKind.puppy.name).foregroundStyle(.primary)
                    Spacer()
                    if agent == .puppy {
                        Image(systemName: "checkmark").font(.footnote.weight(.semibold)).foregroundStyle(Color.accentColor)
                    }
                }
                .padding(.horizontal, 14).padding(.vertical, 10)
            }
            .buttonStyle(.plain)

            Divider()

            ForEach(info.clis, id: \.id) { cli in
                let kind = AgentKind(agentId: cli.id)
                if cli.loggedIn && !cli.models.isEmpty {
                    ForEach(cli.models, id: \.id) { m in
                        let active = agent == kind && (model ?? cli.selectedModel) == m.id
                        Button {
                            chooseCli(kind, cliId: cli.id, model: m.id, effort: m.defaultEffort)
                        } label: {
                            HStack(spacing: 10) {
                                AgentMark(kind: kind, size: 18)
                                VStack(alignment: .leading, spacing: 1) {
                                    Text("\(cli.label) · \(m.label)").foregroundStyle(.primary)
                                    if !m.efforts.isEmpty {
                                        Text(m.efforts.joined(separator: " / "))
                                            .font(.caption2).foregroundStyle(.secondary)
                                    }
                                }
                                Spacer()
                                if active {
                                    Image(systemName: "checkmark").font(.footnote.weight(.semibold)).foregroundStyle(Color.accentColor)
                                }
                            }
                            .padding(.horizontal, 14).padding(.vertical, 9)
                        }
                        .buttonStyle(.plain)
                        Divider()
                    }
                } else {
                    Button {
                        chooseCli(kind, cliId: cli.id, model: cli.selectedModel, effort: cli.selectedEffort)
                    } label: {
                        HStack(spacing: 10) {
                            AgentMark(kind: kind, size: 18)
                            Text(cli.label).foregroundStyle(.primary)
                            Spacer()
                            if agent == kind {
                                Image(systemName: "checkmark").font(.footnote.weight(.semibold)).foregroundStyle(Color.accentColor)
                            }
                        }
                        .padding(.horizontal, 14).padding(.vertical, 10)
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        .font(.subheadline)
        .frame(maxWidth: 300)
        .glassEffect(.regular, in: .rect(cornerRadius: 20))
        .shadow(color: .black.opacity(0.14), radius: 18, y: 8)
        .frame(maxWidth: .infinity, alignment: .trailing)
        .padding(.horizontal, 12)
    }
    #endif

    private var pickerLabel: String {
        if let m = model ?? selectedCliInfo?.selectedModel, agent != .puppy {
            let display = selectedCliInfo?.models.first(where: { $0.id == m })?.label ?? m
            return "\(agent.name) · \(display)"
        }
        return agent.name
    }

    private var prompt: String {
        if let placeholder { return placeholder }
        if personal {
            guard currentPick != nil, let picked = picker.picked else {
                return picker.needsSelection ? String(localized: "Choose a model…") : String(localized: "Ask…")
            }
            return String(localized: "Ask \(picker.modelLabel.map(chatModelHint) ?? picked.label)…")
        }
        // At accessibility sizes the full name would be cut off. The menu still names the Agent.
        if typeSize.isAccessibilitySize { return String(localized: "Ask…") }
        return String(localized: "Ask \(agent.name)…")
    }

    /// The sheet shows the place above the row; the computer page already says where it runs.
    private var composer: some View {
        ComposerBar(text: input, placeholder: prompt, typing: $typing, identifier: "starter-composer",
                    leading: agentMenu, canSend: canSend, send: send) {
            if let draft, !draft.references.isEmpty {
                WorkspaceFileChips(draft: draft)
            }
            if showPlace, let p = place, let c = store.directory.computer(p.cid) {
                HStack(spacing: 6) {
                    ComputerMark(c, size: 16)
                    Text(p.folder.map(c.label(for:)) ?? c.name).lineLimit(1)
                }
                .font(.footnote).foregroundStyle(.secondary)
                .padding(.horizontal, 13).padding(.top, 5)
            }
        }
    }

    @ViewBuilder private var agentMenu: some View {
        if personal, let place {
            HostAgentMenu(place: place, picker: picker)
                .id(place).id(registration)
        } else { cloudMenu }
    }

    private var cloudMenu: some View {
        Menu {
            if !store.capabilities.personalAgents {
                ForEach(store.agents(on: place?.cid)) { k in
                    if k.models.count > 1 {
                        Menu {
                            ForEach(k.models, id: \.self) { m in
                                Button {
                                    agent = k
                                    model = m
                                    effort = nil
                                } label: {
                                    if agent == k && (model ?? k.models.first) == m { Label(m, systemImage: "checkmark") } else { Text(m) }
                                }
                            }
                        } label: { Label(k.name, image: k.asset) }
                    } else {
                        Button {
                            agent = k
                            model = nil
                            effort = nil
                        } label: {
                            if k.hasAsset { Label(k.name, image: k.asset) } else { Label(k.name, systemImage: "terminal") }
                        }
                    }
                }
            } else {
                Button {
                    agent = .puppy
                    model = nil
                    effort = nil
                    if let cid = place?.cid { store.selectPersonalAgent(cid, cliId: nil, model: nil, effort: nil) }
                } label: {
                    if agent == .puppy { Label(AgentKind.puppy.name, systemImage: "checkmark") }
                    else { Text(AgentKind.puppy.name) }
                }
                if let info = agentsInfo, !info.unsupported {
                    Divider()
                    ForEach(info.clis, id: \.id) { cli in
                        cliMenuItem(cli)
                    }
                }
            }
        } label: {
            // v7: the face of the Agent that will take this chat; tap to switch Agents.
            AgentMark(kind: agent, size: 22)
        }
        .accessibilityLabel(pickerLabel)
        .accessibilityHint("Change the Agent")
        .accessibilityIdentifier("agent-menu")
    }

    @ViewBuilder
    private func cliMenuItem(_ cli: CliAgentInfo) -> some View {
        let kind = AgentKind(agentId: cli.id)
        if cli.loggedIn && !cli.models.isEmpty {
            Menu {
                ForEach(cli.models, id: \.id) { m in
                    if !m.efforts.isEmpty {
                        Menu {
                            ForEach(m.efforts, id: \.self) { eff in
                                Button {
                                    chooseCli(kind, cliId: cli.id, model: m.id, effort: eff)
                                } label: {
                                    let active = agent == kind && (model ?? cli.selectedModel) == m.id && (effort ?? cli.selectedEffort) == eff
                                    if active { Label(eff, systemImage: "checkmark") } else { Text(eff) }
                                }
                            }
                        } label: { Text(m.label) }
                    } else {
                        Button {
                            chooseCli(kind, cliId: cli.id, model: m.id, effort: nil)
                        } label: {
                            if agent == kind && (model ?? cli.selectedModel) == m.id { Label(m.label, systemImage: "checkmark") }
                            else { Text(m.label) }
                        }
                    }
                }
            } label: {
                if agent == kind { Label(cli.label, systemImage: "checkmark") }
                else { Text(cli.label) }
            }
        } else {
            Button {
                chooseCli(kind, cliId: cli.id, model: cli.selectedModel, effort: cli.selectedEffort)
            } label: {
                if agent == kind { Label(cli.label, systemImage: "checkmark") }
                else if kind.hasAsset { Label(cli.label, image: kind.asset) }
                else { Text(cli.label) }
            }
        }
    }

    private func chooseCli(_ kind: AgentKind, cliId: String, model m: String?, effort e: String?) {
        agent = kind
        model = m
        effort = e
        if let cid = place?.cid {
            store.selectPersonalAgent(cid, cliId: cliId, model: m, effort: e)
        }
    }

    private var byoBlocked: Bool {
        guard store.capabilities.personalAgents, agent != .puppy else { return false }
        return !(selectedCliInfo?.loggedIn ?? false)
    }

    private var canSend: Bool {
        guard let place, let c = store.directory.computer(place.cid), c.canSend(in: place.folder) else { return false }
        guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return false }
        return personal ? currentPick != nil : !byoBlocked
    }

    private func send() {
        guard let p = place, canSend else { return }
        let pick = personal ? currentPick : nil
        let chosenModel = personal ? pick?.model : model ?? selectedCliInfo?.selectedModel
        let chosenEffort = personal ? pick?.effort : effort ?? selectedCliInfo?.selectedEffort
        let selected = pick.map { AgentKind(agentId: $0.provider) } ?? agent
        let id = store.newChat(on: p.cid, folder: p.folder, agent: selected, model: chosenModel, effort: chosenEffort,
                               mode: pick?.mode, workspaceFiles: draft?.references ?? [],
                               text: text.trimmingCharacters(in: .whitespacesAndNewlines))
        guard let chat = store.directory.chat(id), chat.error == nil else {
            sendError = store.directory.chat(id)?.error ?? String(localized: "Couldn’t send. Your message is still here.")
            return
        }
        if personal { chat.replyModelLabel = picker.modelLabel }
        sendError = nil
        text = ""
        draft?.references = []
        typing = false
        sent(id)
    }
}
