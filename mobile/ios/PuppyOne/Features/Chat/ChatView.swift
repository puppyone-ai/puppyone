import SwiftUI
import UIKit

struct ChatView: View {
    let id: String
    @Environment(AppStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var draft = ""
    @State private var attachments: [String] = []
    @State private var sheet: ChatSheet?
    @State private var approvalHidden = false
    @State private var renaming = false
    @State private var newName = ""
    @State private var confirmDelete = false
    @FocusState private var typing: Bool

    enum ChatSheet: String, Identifiable {
        case agent, attach
        var id: String { rawValue }
    }

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("ChatView")
        #endif
        if let ch = store.directory.chat(id), let c = store.directory.computer(ch.c) {
            let expanded = store.navigator.islandExpanded && c.isCloud
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if ch.turns.isEmpty && store.syncsRemoteHistory && !ch.id.hasPrefix("new-") {
                        ProgressView().frame(maxWidth: .infinity).padding(.top, 160)
                    } else if ch.turns.isEmpty { EmptyChat(chat: ch, computer: c).padding(.top, 120) }
                    ForEach(Array(ch.turns.enumerated()), id: \.element.id) { ti, turn in
                        TurnView(
                            turn: turn,
                            index: ti,
                            live: ti == ch.turns.count - 1 && ch.st == .working,
                            agent: ch.agent,
                            isCloud: c.isCloud,
                            computerId: c.id,
                            computerName: c.name,
                            stamp: Turn.stamp(for: turn.startedAt, after: ti > 0 ? ch.turns[ti - 1].startedAt : nil),
                            expandedSteps: ch.expandedKeys(forTurn: ti),
                            onToggleStep: { key in ch.toggleStep(key) },
                            onOpenDiff: { cid, commit, path in store.navigator.path.append(.diff(cid, commit, path)) }
                        )
                        .equatable()
                    }
                }
                .padding(.horizontal, 16)
                .padding(.bottom, 12)
            }
            .defaultScrollAnchor(.bottom)
            .scrollDismissesKeyboard(.interactively)
            .safeAreaInset(edge: .top) {
                if expanded { ExpandedHeader(chat: ch, computer: c, menu: { menu(ch, c) }) }
            }
            .safeAreaInset(edge: .bottom) {
                VStack(spacing: 8) {
                    StatusBanner(chat: ch, computer: c)
                    if ch.agent != .puppy, let status = store.agentsInfo(for: c.id)?.status {
                        AgentSetupCard(computerId: c.id, status: status)
                            .padding(.horizontal, 12)
                    }
                    if let error = ch.error {
                        Text(error).font(.footnote).foregroundStyle(.secondary).lineLimit(3).padding(.horizontal, 20)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    if ch.st == .approval, approvalHidden, let ask = ch.turns.last?.ask {
                        Button { approvalHidden = false } label: {
                            HStack(spacing: 10) {
                                AgentMark(kind: ch.agent, size: 18)
                                VStack(alignment: .leading, spacing: 1) {
                                    Text("\(ch.agent.name) wants to run").font(.subheadline.weight(.semibold))
                                    Text(ask.cmd).font(.caption.monospaced()).foregroundStyle(.secondary).lineLimit(1)
                                }
                                Spacer()
                                Text("Review").font(.subheadline.weight(.semibold))
                            }
                            .padding(.horizontal, 16).padding(.vertical, 10)
                        }
                        .buttonStyle(.plain)
                        .glassEffect(.regular, in: .rect(cornerRadius: 22))
                        .padding(.horizontal, 12)
                    }
                    Composer(chat: ch, draft: $draft, attachments: $attachments, typing: $typing,
                             attach: { sheet = .attach })
                }
            }
            .navigationTitle(ch.t)
            .navigationBarTitleDisplayMode(.inline)
            .toolbarVisibility(expanded ? .hidden : .visible, for: .navigationBar)
            .toolbar {
                // Who you're talking to, in one pill: tap it to change the Agent.
                ToolbarItem(placement: .principal) {
                    Button { sheet = .agent } label: {
                        HStack(spacing: 7) {
                            AgentMark(kind: ch.agent, size: 20)
                            Text(ch.t).font(.headline).lineLimit(1)
                        }
                        .padding(.leading, 12).padding(.trailing, 16).frame(height: 44)
                        .contentShape(Capsule())
                    }
                    .buttonStyle(.plain)
                    .glassEffect(.regular.interactive(), in: .capsule)
                    .accessibilityLabel("\(ch.t), \(ch.agent.name)")
                    .accessibilityHint("Change the Agent")
                    .accessibilityIdentifier("chat-title")
                }
                ToolbarItem(placement: .topBarTrailing) { menu(ch, c) }
            }
            .sheet(item: $sheet) { s in
                switch s {
                case .agent: AgentPicker(chatId: id).presentationDetents([.medium, .large])
                case .attach: AttachSheet(computer: c) { attachments.append($0) }.presentationDetents([.height(360)])
                }
            }
            .sheet(isPresented: Binding(get: { ch.st == .approval && !approvalHidden && ch.turns.last?.ask != nil },
                                        set: { if !$0 { approvalHidden = true } })) {
                ApprovalSheet(chat: ch, computer: c).presentationDetents([.height(410)])
            }
            .alert("Rename chat", isPresented: $renaming) {
                TextField("Name", text: $newName)
                Button("Cancel", role: .cancel) {}
                Button("Rename") { store.renameChat(id, to: newName) }
            }
            .confirmationDialog("Delete this chat?", isPresented: $confirmDelete, titleVisibility: .visible) {
                Button("Delete Chat", role: .destructive) { store.deleteChat(id) }
            } message: { Text("The chat goes away on every device. Files the Agent changed stay as they are.") }
            .onChange(of: ch.st) { _, st in if st == .approval { approvalHidden = false } }
            .onAppear {
                store.openChat(id)
                if store.shouldAutoFocusEmptyChat(ch) { typing = true }
            }
            .onDisappear {
                store.closeChat(id)
                if store.islandChat == nil { store.navigator.islandExpanded = false }
            }
        }
    }

    @ViewBuilder
    private func menu(_ ch: ChatModel, _ c: Computer) -> some View {
        Menu {
            if store.capabilities.chatEdits {
                Button {
                    newName = ch.t
                    renaming = true
                } label: { Label("Rename", systemImage: "pencil") }
            }
            if store.capabilities.terminal {
                Button { store.navigator.path.append(.terminal(c.id, ch.f)) } label: { Label("Open Terminal", systemImage: "apple.terminal") }
            }
            Button {
                if ch.f == nil { store.navigator.computerTab[c.id] = .files }
                store.navigator.path.append(ch.f.map { .folder(c.id, $0.split(separator: "/").map(String.init)) } ?? .computerDetails(c.id))
            } label: { Label("Show in Files", systemImage: "folder") }
            if c.isCloud {
                Button { withAnimation(.spring(duration: 0.45)) { store.navigator.islandExpanded = true } } label: { Label("Show Screen", systemImage: "display") }
            }
            Button { UIPasteboard.general.string = "https://puppyone.ai/c/\(ch.id)" } label: { Label("Copy Link", systemImage: "link") }
            if store.capabilities.chatEdits {
                Divider()
                Button(role: .destructive) { confirmDelete = true } label: { Label("Delete", systemImage: "trash") }
            }
        } label: { Image(systemName: "ellipsis") }
    }
}

/// When the screen hangs open from the island, the navigation bar hides; this row sits under the screen instead.
private struct ExpandedHeader<M: View>: View {
    @Environment(AppStore.self) private var store
    var chat: ChatModel
    var computer: Computer
    var menu: () -> M

    var body: some View {
        VStack(spacing: 0) {
            Color.clear.frame(height: IslandScreen.panelHeight - Island.safeTop + Island.top + 6)
            HStack {
                Button { store.navigator.path.removeLast() } label: { Image(systemName: "chevron.backward").font(.body.weight(.medium)).frame(width: 44, height: 44) }
                    .buttonStyle(.glass).buttonBorderShape(.circle)
                Spacer()
                VStack(spacing: 1) {
                    Text(chat.t).font(.headline).lineLimit(1)
                    Text("\(computer.name) · \(chat.folderName)").font(.footnote).foregroundStyle(.secondary)
                }
                Spacer()
                menu().buttonStyle(.glass).buttonBorderShape(.circle)
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 4)
        }
    }
}

private struct EmptyChat: View {
    var chat: ChatModel
    var computer: Computer
    var body: some View {
        VStack(spacing: 10) {
            AgentMark(kind: chat.agent, size: 40)
            Text(chat.agent.name).font(.title3.weight(.semibold))
            HStack(spacing: 6) {
                ComputerMark(computer, size: 16)
                Text("\(computer.name) · \(chat.folderName)").foregroundStyle(.secondary)
            }
            .font(.subheadline)
        }
        .frame(maxWidth: .infinity)
    }
}
