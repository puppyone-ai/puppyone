import SwiftUI

/// A new chat: pick where it works (a computer's folder), pick the Agent, say what to do.
struct NewChatSheet: View {
    @Environment(Store.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var place: Place?
    @State private var agent: AgentKind = .codex
    @State private var model: String?
    @State private var text = ""
    @FocusState private var typing: Bool

    var body: some View {
        NavigationStack {
            List {
                ForEach(store.computers.filter { $0.status != .creating }) { c in
                    Section {
                        ForEach(c.folders, id: \.self) { f in
                            Button { place = Place(cid: c.id, folder: f) } label: {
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
                Color.clear.frame(height: 90).listRowBackground(Color.clear)
            }
            .listStyle(.insetGrouped)
            .navigationTitle("Where it works")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(role: .cancel) { dismiss() } }
            }
            .safeAreaInset(edge: .bottom) { composer }
        }
        .onAppear {
            if let p = store.newChatPlace { place = Place(cid: p.cid, folder: p.folder ?? store.computer(p.cid)?.folders.first) }
            else if let c = store.computers.first(where: { $0.status.isUp && $0.isCloud }) ?? store.computers.first {
                place = Place(cid: c.id, folder: c.folders.first)
            }
            text = store.newChatText
            typing = !text.isEmpty
            if !store.agents(on: place?.cid).contains(agent) { agent = store.agents(on: place?.cid).first ?? .puppy }
        }
        .onDisappear { store.newChatPlace = nil; store.newChatText = "" }
    }

    private func note(_ c: Computer) -> String? {
        switch c.status {
        case .asleep: "Asleep · wakes when you send"
        case .offline: "Offline · runs when it’s back"
        case .waking, .restarting: c.status.label
        default: nil
        }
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
                Menu {
                    ForEach(store.agents(on: place?.cid)) { k in
                        if k.models.count > 1 {
                            Menu {
                                ForEach(k.models, id: \.self) { m in
                                    Button { agent = k; model = m } label: {
                                        if agent == k && (model ?? k.models.first) == m { Label(m, systemImage: "checkmark") } else { Text(m) }
                                    }
                                }
                            } label: { Label(k.name, image: k.asset) }
                        } else {
                            Button { agent = k; model = nil } label: { Label(k.name, image: k.asset) }
                        }
                    }
                } label: {
                    HStack(spacing: 6) {
                        AgentMark(kind: agent, size: 16)
                        Text(agent.name)
                        Image(systemName: "chevron.up.chevron.down").font(.caption2.weight(.medium)).foregroundStyle(.secondary)
                    }
                    .font(.subheadline).foregroundStyle(.primary)
                }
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

    private var canSend: Bool { place != nil && !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    private func send() {
        guard let p = place else { return }
        let id = store.newChat(on: p.cid, folder: p.folder, agent: agent, model: model, text: text.trimmingCharacters(in: .whitespacesAndNewlines))
        dismiss()
        store.path.append(.chat(id))
    }
}
