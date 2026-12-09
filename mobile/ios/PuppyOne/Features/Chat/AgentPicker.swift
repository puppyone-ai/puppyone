import SwiftUI

struct AgentPicker: View {
    @Environment(AppStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    var chatId: String

    var body: some View {
        @Bindable var store = store
        let ch = store.chat(chatId)
        let cid = ch?.c
        let info = cid.flatMap { store.agentsInfo(for: $0) }
        let selectedCli = (ch != nil && ch!.agent != .puppy) ? info?.clis.first(where: { $0.id == ch!.a }) : nil
        NavigationStack {
            List {
                if let cid, let status = info?.status, ch?.agent != .puppy {
                    Section {
                        AgentSetupCard(computerId: cid, status: status)
                            .listRowInsets(EdgeInsets())
                            .listRowBackground(Color.clear)
                    }
                }
                Section("Agent") {
                    switch store.backend.agentCatalogMode {
                    case .staticList:
                        ForEach(store.agents(on: cid)) { k in
                            Button { store.setAgent(chatId, k, model: k.models.first) } label: {
                                HStack(spacing: 12) {
                                    AgentMark(kind: k, size: 22)
                                    Text(k.name).foregroundStyle(.primary)
                                    Spacer()
                                    if ch?.agent == k { Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(Color.accentColor) }
                                }
                            }
                        }
                    case .dynamic:
                        Button { store.setAgent(chatId, .puppy, model: nil, effort: nil) } label: {
                            HStack(spacing: 12) {
                                AgentMark(kind: .puppy, size: 22)
                                Text(AgentKind.puppy.name).foregroundStyle(.primary)
                                Spacer()
                                if ch?.agent == .puppy { Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(Color.accentColor) }
                            }
                        }
                        if let info, !info.unsupported {
                            ForEach(info.clis, id: \.id) { cli in
                                let kind = AgentKind(agentId: cli.id)
                                Button {
                                    store.setAgent(chatId, kind, model: cli.selectedModel, effort: cli.selectedEffort)
                                } label: {
                                    HStack(spacing: 12) {
                                        AgentMark(kind: kind, size: 22)
                                        VStack(alignment: .leading, spacing: 2) {
                                            Text(cli.label).foregroundStyle(.primary)
                                            if !cli.loggedIn {
                                                Text("Sign in required").font(.caption).foregroundStyle(.secondary)
                                            }
                                        }
                                        Spacer()
                                        if ch?.agent == kind { Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(Color.accentColor) }
                                    }
                                }
                            }
                        }
                    }
                }
                if store.backend.agentCatalogMode == .staticList, let ch, ch.agent.models.count > 1 {
                    Section("Model") {
                        ForEach(ch.agent.models, id: \.self) { m in
                            Button { store.setAgent(chatId, ch.agent, model: m) } label: {
                                HStack {
                                    Text(m).foregroundStyle(.primary)
                                    Spacer()
                                    if (ch.model ?? ch.agent.models.first) == m { Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(Color.accentColor) }
                                }
                            }
                        }
                    }
                } else if let ch, let cli = selectedCli, cli.loggedIn, !cli.models.isEmpty {
                    Section("Model") {
                        ForEach(cli.models, id: \.id) { m in
                            Button { store.setAgent(chatId, ch.agent, model: m.id, effort: ch.effort ?? m.defaultEffort) } label: {
                                HStack {
                                    Text(m.label).foregroundStyle(.primary)
                                    Spacer()
                                    if (ch.model ?? cli.selectedModel) == m.id { Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(Color.accentColor) }
                                }
                            }
                        }
                    }
                    if let activeModel = cli.models.first(where: { $0.id == (ch.model ?? cli.selectedModel) }), !activeModel.efforts.isEmpty {
                        Section("Reasoning Effort") {
                            ForEach(activeModel.efforts, id: \.self) { eff in
                                Button { store.setAgent(chatId, ch.agent, model: activeModel.id, effort: eff) } label: {
                                    HStack {
                                        Text(eff).foregroundStyle(.primary)
                                        Spacer()
                                        if (ch.effort ?? cli.selectedEffort ?? activeModel.defaultEffort) == eff {
                                            Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(Color.accentColor)
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if let cid {
                        Section {
                            Button(role: .destructive) { store.backend.logoutCli(computerId: cid, cliId: cli.id) } label: {
                                Text("Sign out \(cli.label)")
                            }
                        }
                    }
                }
                Section {
                    Toggle("Ask before running commands", isOn: $store.askBeforeCommands)
                } footer: {
                    Text("Commands that change things outside the folder (push, delete, install) wait for you.")
                }
            }
            .navigationTitle("Agent")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button { dismiss() } label: { Image(systemName: "checkmark") } } }
            .onAppear {
                if let cid { store.backend.probeAgents(computerId: cid) }
            }
        }
    }
}
