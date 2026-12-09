import SwiftUI

/// A new chat: pick where it works (a computer's folder), pick the Agent (Hosted
/// Puppyone Agent or a Personal BYO CLI + model), say what to do.
struct NewChatSheet: View {
    var demoOpenAgentMenu = false
    @Environment(Store.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var place: Place?
    @State private var agent: AgentKind = .puppy
    @State private var model: String?
    @State private var effort: String?
    @State private var text = ""
    @FocusState private var typing: Bool

    var body: some View {
        NavigationStack {
            List {
                ForEach(store.computers.filter { $0.status != .creating }) { c in
                    Section {
                        if c.folders.isEmpty {
                            Button { selectPlace(Place(cid: c.id, folder: nil)) } label: {
                                HStack(spacing: 12) {
                                    Image(systemName: "folder.fill").font(.system(size: 19))
                                        .foregroundStyle(c.status == .offline ? AnyShapeStyle(.tertiary) : AnyShapeStyle(Color.accentColor))
                                        .frame(width: 26)
                                    Text("Home folder").foregroundStyle(c.status == .offline ? .secondary : .primary).lineLimit(1)
                                    Spacer()
                                    if place == Place(cid: c.id, folder: nil) {
                                        Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(Color.accentColor)
                                    }
                                }
                            }
                        } else {
                            ForEach(c.folders, id: \.self) { f in
                                Button { selectPlace(Place(cid: c.id, folder: f)) } label: {
                                    HStack(spacing: 12) {
                                        Image(systemName: "folder.fill").font(.system(size: 19))
                                            .foregroundStyle(c.status == .offline ? AnyShapeStyle(.tertiary) : AnyShapeStyle(Color.accentColor))
                                            .frame(width: 26)
                                        Text(f).foregroundStyle(c.status == .offline ? .secondary : .primary).lineLimit(1)
                                        Spacer()
                                        if place == Place(cid: c.id, folder: f) {
                                            Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(Color.accentColor)
                                        }
                                    }
                                }
                            }
                        }
                    } header: {
                        HStack(spacing: 10) {
                            ComputerMark(c, size: 22, busy: store.isBusy(c.id))
                            Text(c.name).font(.subheadline.weight(.semibold)).foregroundStyle(.primary)
                            Spacer()
                            if let note = note(c) { Text(note).font(.footnote).foregroundStyle(.secondary) }
                        }
                        .textCase(nil)
                    }
                }
                Color.clear.frame(height: 120).listRowBackground(Color.clear)
            }
            .listStyle(.insetGrouped)
            .navigationTitle("Where it works")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(role: .cancel) { dismiss() } }
            }
            .safeAreaInset(edge: .bottom) { bottomBar }
        }
        .onAppear {
            if let p = store.newChatPlace { place = Place(cid: p.cid, folder: p.folder ?? store.computer(p.cid)?.folders.first) }
            else if let c = store.computers.first(where: { $0.status.isUp && $0.isCloud }) ?? store.computers.first {
                place = Place(cid: c.id, folder: c.folders.first)
            }
            text = store.newChatText
            typing = !text.isEmpty
            if let cid = place?.cid {
                if !store.isSample {
                    store.probeAgents(cid)
                    if let sel = store.agentsInfo(for: cid)?.selectedCli {
                        agent = AgentKind(agentId: sel)
                        let cli = store.agentsInfo(for: cid)?.clis.first { $0.id == sel }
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
        }
        .onChange(of: store.computers) { _, next in
            if place == nil, let c = next.first(where: { $0.status.isUp && $0.isCloud }) ?? next.first {
                selectPlace(Place(cid: c.id, folder: c.folders.first))
            }
        }
        .onDisappear { store.newChatPlace = nil; store.newChatText = "" }
    }

    private func selectPlace(_ next: Place) {
        place = next
        if !store.isSample {
            store.probeAgents(next.cid)
            if let info = store.agentsInfo(for: next.cid), let sel = info.selectedCli {
                agent = AgentKind(agentId: sel)
                let cli = info.clis.first { $0.id == sel }
                model = cli?.selectedModel
                effort = cli?.selectedEffort
            } else {
                agent = .puppy
                model = nil
                effort = nil
            }
        }
    }

    private var agentsInfo: ComputerAgentsInfo? {
        guard !store.isSample, let cid = place?.cid else { return nil }
        return store.agentsInfo(for: cid)
    }

    private var selectedCliInfo: CliAgentInfo? {
        guard agent != .puppy else { return nil }
        return agentsInfo?.clis.first { $0.id == agent.rawValue }
    }

    private var bottomBar: some View {
        VStack(spacing: 8) {
            #if DEBUG
            if demoOpenAgentMenu, let info = agentsInfo, !info.unsupported,
               info.clis.contains(where: { !$0.models.isEmpty }) {
                demoExpandedAgentMenu(info)
            }
            #endif
            if let cid = place?.cid, agent != .puppy, let status = agentsInfo?.status {
                AgentSetupCard(computerId: cid, status: status)
                    .padding(.horizontal, 12)
            }
            composer
        }
    }

    #if DEBUG
    /// Debug-only expanded popover rendering the exact core `ComputerAgentsInfo`
    /// CLIs and models so `-PuppyOneByoDemo menu` can show the menu without tapping.
    private func demoExpandedAgentMenu(_ info: ComputerAgentsInfo) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Button {
                agent = .puppy; model = nil; effort = nil
                if let cid = place?.cid { store.selectPersonalAgent(cid, cliId: nil) }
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
                            Text(cli.loggedIn ? cli.label : "\(cli.label) · Sign in").foregroundStyle(.primary)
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

    private func note(_ c: Computer) -> String? {
        switch c.status {
        case .asleep: "Asleep · wakes when you send"
        case .offline: "Offline · runs when it’s back"
        case .waking, .restarting: c.status.label
        default: nil
        }
    }

    private var pickerLabel: String {
        if let m = model ?? selectedCliInfo?.selectedModel, agent != .puppy {
            let display = selectedCliInfo?.models.first(where: { $0.id == m })?.label ?? m
            return "\(agent.name) · \(display)"
        }
        return agent.name
    }

    private var composer: some View {
        VStack(alignment: .leading, spacing: 8) {
            TextField("Ask \(agent.name)…", text: $text, axis: .vertical)
                .lineLimit(1...6)
                .focused($typing)
                .padding(.horizontal, 6)
            HStack(spacing: 8) {
                if let p = place, let c = store.computer(p.cid) {
                    HStack(spacing: 6) {
                        ComputerMark(c, size: 16)
                        Text(p.folder ?? c.name).lineLimit(1)
                    }
                    .font(.subheadline).foregroundStyle(.secondary)
                }
                Spacer()
                agentMenu
                Button(action: send) {
                    Image(systemName: "arrow.up").font(.body.weight(.semibold))
                        .foregroundStyle(canSend ? Color(.systemBackground) : Color.secondary)
                        .frame(width: 36, height: 36)
                        .background(Circle().fill(canSend ? Color.primary : Color(.secondarySystemFill)))
                }
                .disabled(!canSend)
                .accessibilityLabel("Send")
            }
        }
        .padding(12)
        .glassEffect(.regular, in: .rect(cornerRadius: 26))
        .padding(.horizontal, 12)
        .padding(.bottom, 6)
    }

    private var agentMenu: some View {
        Menu {
            if store.isSample {
                ForEach(store.agents(on: place?.cid)) { k in
                    if k.models.count > 1 {
                        Menu {
                            ForEach(k.models, id: \.self) { m in
                                Button { agent = k; model = m; effort = nil } label: {
                                    if agent == k && (model ?? k.models.first) == m { Label(m, systemImage: "checkmark") } else { Text(m) }
                                }
                            }
                        } label: { Label(k.name, image: k.asset) }
                    } else {
                        Button { agent = k; model = nil; effort = nil } label: {
                            if k.hasAsset { Label(k.name, image: k.asset) } else { Label(k.name, systemImage: "terminal") }
                        }
                    }
                }
            } else {
                Button {
                    agent = .puppy; model = nil; effort = nil
                    if let cid = place?.cid { store.selectPersonalAgent(cid, cliId: nil) }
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
            HStack(spacing: 6) {
                AgentMark(kind: agent, size: 16)
                Text(pickerLabel).lineLimit(1)
                Image(systemName: "chevron.up.chevron.down").font(.caption2.weight(.medium)).foregroundStyle(.secondary)
            }
            .font(.subheadline).foregroundStyle(.primary)
        }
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
                Divider()
                Button(role: .destructive) {
                    if let cid = place?.cid { store.logoutCli(cid, cliId: cli.id) }
                } label: { Label("Sign out \(cli.label)", systemImage: "rectangle.portrait.and.arrow.right") }
            } label: {
                if agent == kind { Label(cli.label, systemImage: "checkmark") }
                else { Text(cli.label) }
            }
        } else {
            Button {
                chooseCli(kind, cliId: cli.id, model: cli.selectedModel, effort: cli.selectedEffort)
            } label: {
                let subtitle = cli.loggedIn ? cli.label : "\(cli.label) · Sign in"
                if agent == kind { Label(subtitle, systemImage: "checkmark") }
                else { Text(subtitle) }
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
        guard !store.isSample, agent != .puppy else { return false }
        return !(selectedCliInfo?.loggedIn ?? false)
    }

    private var canSend: Bool {
        place != nil && !byoBlocked && !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func send() {
        guard let p = place else { return }
        let chosenModel = model ?? selectedCliInfo?.selectedModel
        let chosenEffort = effort ?? selectedCliInfo?.selectedEffort
        let id = store.newChat(on: p.cid, folder: p.folder, agent: agent, model: chosenModel, effort: chosenEffort, text: text.trimmingCharacters(in: .whitespacesAndNewlines))
        dismiss()
        store.path.append(.chat(id))
    }
}
