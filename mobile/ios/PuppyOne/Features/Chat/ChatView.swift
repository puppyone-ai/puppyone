import PhotosUI
import SwiftUI
import UIKit
import UniformTypeIdentifiers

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

    enum ChatSheet: String, Identifiable { case agent, attach, timeline; var id: String { rawValue } }

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("ChatView")
        #endif
        if let ch = store.chat(id), let c = store.computer(ch.c) {
            let expanded = store.islandExpanded && c.isCloud
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if ch.turns.isEmpty && store.backend.syncsRemoteHistory && !ch.id.hasPrefix("new-") {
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
                            expandedSteps: ch.expandedKeys(forTurn: ti),
                            onToggleStep: { key in ch.toggleStep(key) },
                            onOpenDiff: { cid, commit, path in store.path.append(.diff(cid, commit, path)) },
                            showTimeline: { sheet = .timeline }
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
                    Composer(chat: ch, computer: c, draft: $draft, attachments: $attachments, typing: $typing,
                             pickAgent: { sheet = .agent }, attach: { sheet = .attach })
                }
            }
            .navigationTitle(ch.t)
            .navigationSubtitle("\(c.name) · \(ch.folderName)")
            .navigationBarTitleDisplayMode(.inline)
            .toolbarVisibility(expanded ? .hidden : .visible, for: .navigationBar)
            .toolbar { ToolbarItem(placement: .topBarTrailing) { menu(ch, c) } }
            .sheet(item: $sheet) { s in
                switch s {
                case .agent: AgentPicker(chatId: id).presentationDetents([.medium, .large])
                case .attach: AttachSheet(computer: c) { attachments.append($0) }.presentationDetents([.height(360)])
                case .timeline: TimelineSheet(turn: ch.turns.last).presentationDetents([.medium, .large])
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
                if store.backend.shouldAutoFocusEmptyChat(ch) { typing = true }
            }
            .onDisappear {
                store.closeChat(id)
                if store.islandChat == nil { store.islandExpanded = false }
            }
        }
    }

    @ViewBuilder
    private func menu(_ ch: ChatModel, _ c: Computer) -> some View {
        Menu {
            if store.capabilities.chatEdits {
                Button { newName = ch.t; renaming = true } label: { Label("Rename", systemImage: "pencil") }
            }
            if store.capabilities.terminal {
                Button { store.path.append(.terminal(c.id, ch.f)) } label: { Label("Open Terminal", systemImage: "apple.terminal") }
            }
            Button {
                if ch.f == nil { store.computerTab[c.id] = .files }
                store.path.append(ch.f.map { .folder(c.id, $0.split(separator: "/").map(String.init)) } ?? .computerDetails(c.id))
            } label: { Label("Show in Files", systemImage: "folder") }
            if c.isCloud {
                Button { withAnimation(.spring(duration: 0.45)) { store.islandExpanded = true } } label: { Label("Show Screen", systemImage: "display") }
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
                Button { store.path.removeLast() } label: { Image(systemName: "chevron.backward").font(.body.weight(.medium)).frame(width: 44, height: 44) }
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

// MARK: a turn

struct TurnView: View, Equatable {
    var turn: Turn
    var index: Int
    var live: Bool
    var agent: AgentKind
    var isCloud: Bool
    var computerId: String
    var computerName: String
    var expandedSteps: Set<String>
    var onToggleStep: (String) -> Void
    var onOpenDiff: (String, String?, String) -> Void
    var showTimeline: () -> Void

    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.turn == rhs.turn &&
        lhs.index == rhs.index &&
        lhs.live == rhs.live &&
        lhs.agent == rhs.agent &&
        lhs.isCloud == rhs.isCloud &&
        lhs.computerId == rhs.computerId &&
        lhs.computerName == rhs.computerName &&
        lhs.expandedSteps == rhs.expandedSteps
    }

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("TurnView#\(index)")
        #endif
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Spacer(minLength: 60)
                VStack(alignment: .trailing, spacing: 6) {
                    if !turn.attachments.isEmpty {
                        HStack { ForEach(turn.attachments, id: \.self) { Label($0, systemImage: "paperclip").font(.footnote).padding(.horizontal, 10).padding(.vertical, 6).background(Capsule().fill(Color(.secondarySystemFill))) } }
                    }
                    Text(turn.u)
                        .padding(.horizontal, 14).padding(.vertical, 10)
                        .background(RoundedRectangle(cornerRadius: 20, style: .continuous).fill(Color(.systemGray5)))
                        .textSelection(.enabled)
                }
            }
            .padding(.top, 20).padding(.bottom, 16)

            if turn.queued {
                Label("Waiting for \(computerName) to come back", systemImage: "clock").font(.footnote).foregroundStyle(.secondary)
            } else {
                Button(action: showTimeline) {
                    HStack(spacing: 10) {
                        if live, let start = turn.startedAt {
                            TimelineView(.periodic(from: .now, by: 1)) { ctx in
                                Text("Working for \(clock(ctx.date.timeIntervalSince(start)))").monospacedDigit()
                            }
                        } else if let w = turn.worked {
                            Text("Worked for \(fmtSeconds(w))")
                        } else {
                            Text("Thinking…")
                        }
                        Ribbon(spans: turn.tl, live: live)
                        Spacer()
                        Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(.tertiary)
                    }
                    .font(.footnote).foregroundStyle(.secondary)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .padding(.bottom, 6)

                ForEach(Array(turn.steps.enumerated()), id: \.element.id) { si, step in
                    let key = "\(index):\(si)"
                    StepRow(
                        step: step,
                        isOpen: expandedSteps.contains(key),
                        computerId: computerId,
                        onToggle: { onToggleStep(key) },
                        onOpenDiff: onOpenDiff
                    )
                }
                if !turn.mdBlocks.isEmpty {
                    MarkdownView(blocks: turn.mdBlocks).padding(.top, 10)
                } else if !turn.a.isEmpty {
                    BlocksView(blocks: turn.a).padding(.top, 10)
                }
            }
        }
    }
}

private struct StepRow: View {
    var step: Step
    var isOpen: Bool
    var computerId: String
    var onToggle: () -> Void
    var onOpenDiff: (String, String?, String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Button {
                if step.k == .edit, let d = step.diff, d.count == 3, let path = d[2] {
                    onOpenDiff(d[0] ?? computerId, d[1], path)
                } else if step.out != nil || step.list != nil {
                    withAnimation(.snappy) { onToggle() }
                }
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: symbol).font(.subheadline).foregroundStyle(.secondary).frame(width: 20)
                    Text(step.v)
                    Text(step.o).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 6)
                    if step.live == true { ProgressView().controlSize(.small) }
                    else if let m = step.m { Text(m).font(.footnote).foregroundStyle(step.failed == true ? Color.red : Color.secondary.opacity(0.7)) }
                }
                .font(.subheadline)
                .frame(minHeight: 32)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            if isOpen {
                if let list = step.list {
                    VStack(alignment: .leading, spacing: 4) { ForEach(list, id: \.self) { Text($0) } }
                        .font(.footnote).foregroundStyle(.secondary).padding(.leading, 30)
                }
                if let out = step.out {
                    ScrollView(.horizontal, showsIndicators: false) {
                        Text(out).font(.system(.caption, design: .monospaced)).padding(12)
                    }
                    .background(RoundedRectangle(cornerRadius: 12).fill(Color(.secondarySystemFill).opacity(0.6)))
                    .padding(.leading, 30)
                }
            }
        }
    }

    private var symbol: String {
        switch step.k { case .explore: "safari"; case .run: "apple.terminal"; case .edit: "pencil"; case .think: "brain" }
    }
}

// MARK: composer

private struct Composer: View {
    @Environment(AppStore.self) private var store
    var chat: ChatModel
    var computer: Computer
    @Binding var draft: String
    @Binding var attachments: [String]
    var typing: FocusState<Bool>.Binding
    var pickAgent: () -> Void
    var attach: () -> Void

    var body: some View {
        let working = chat.st == .working
        VStack(alignment: .leading, spacing: 8) {
            if !attachments.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack {
                        ForEach(attachments, id: \.self) { a in
                            HStack(spacing: 4) {
                                Image(systemName: "paperclip"); Text(a)
                                Button { attachments.removeAll { $0 == a } } label: { Image(systemName: "xmark.circle.fill") }.buttonStyle(.plain).foregroundStyle(.secondary)
                            }
                            .font(.footnote).padding(.horizontal, 10).padding(.vertical, 6)
                            .background(Capsule().fill(Color(.secondarySystemFill)))
                        }
                    }
                }
            }
            TextField(placeholder(working), text: $draft, axis: .vertical)
                .lineLimit(1...6)
                .focused(typing)
                .padding(.horizontal, 6)
            HStack(spacing: 8) {
                if store.capabilities.attachments {
                    Button(action: attach) { Image(systemName: "plus").font(.body.weight(.medium)).frame(width: 36, height: 36) }
                        .buttonStyle(.plain).background(Circle().fill(Color(.secondarySystemFill).opacity(0.7)))
                }
                Spacer()
                Button(action: pickAgent) {
                    HStack(spacing: 6) {
                        AgentMark(kind: chat.agent, size: 16)
                        Text(chat.agent.name)
                        Image(systemName: "chevron.up.chevron.down").font(.caption2.weight(.medium)).foregroundStyle(.secondary)
                    }
                    .font(.subheadline)
                }
                .buttonStyle(.plain)
                if working && draft.isEmpty {
                    Button { store.stop(chat.id) } label: {
                        Image(systemName: "stop.fill").font(.footnote).foregroundStyle(Color(.systemBackground))
                            .frame(width: 36, height: 36).background(Circle().fill(Color.primary))
                    }
                    .accessibilityLabel("Stop")
                } else {
                    Button(action: send) {
                        Image(systemName: "arrow.up").font(.body.weight(.semibold))
                            .foregroundStyle(draft.isEmpty ? Color.secondary : Color(.systemBackground))
                            .frame(width: 36, height: 36)
                            .background(Circle().fill(draft.isEmpty ? Color(.secondarySystemFill) : Color.primary))
                    }
                    .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .accessibilityLabel("Send")
                }
            }
        }
        .padding(.leading, 12).padding(.trailing, 8).padding(.top, 12).padding(.bottom, 8)
        .glassEffect(.regular, in: .rect(cornerRadius: 26))
        .padding(.horizontal, 12)
        .padding(.bottom, 4)
    }

    private func placeholder(_ working: Bool) -> String {
        if working { return "Add to the queue" }
        if chat.turns.isEmpty { return "Ask \(chat.agent.name)…" }
        return "Send follow-up"
    }

    private func send() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        store.send(chat.id, text: text, attachments: attachments)
        draft = ""
        attachments = []
    }
}

/// One line above the composer when the computer is asleep, waking or offline.
private struct StatusBanner: View {
    @Environment(AppStore.self) private var store
    var chat: ChatModel
    var computer: Computer

    var body: some View {
        switch computer.status {
        case .asleep:
            HStack {
                Image(systemName: "moon.zzz").foregroundStyle(.secondary)
                Text("\(computer.name) is asleep. Sending wakes it (about 10 s).").font(.footnote).foregroundStyle(.secondary)
                Spacer()
                if store.capabilities.computerActions {
                    Button("Wake Now") { store.backend.wake(computerId: computer.id) }.font(.footnote.weight(.semibold))
                }
            }
            .padding(.horizontal, 20)
        case .waking, .restarting:
            HStack(spacing: 8) { ProgressView().controlSize(.small); Text("\(computer.name) is \(computer.status == .waking ? "waking up" : "restarting")…").font(.footnote).foregroundStyle(.secondary); Spacer() }
                .padding(.horizontal, 20)
        case .offline:
            HStack {
                Image(systemName: "wifi.slash").foregroundStyle(.secondary)
                Text("\(computer.name) is offline. Messages wait and send when it’s back.").font(.footnote).foregroundStyle(.secondary)
                Spacer()
            }
            .padding(.horizontal, 20)
        default:
            EmptyView()
        }
    }
}

// MARK: sheets

private struct ApprovalSheet: View {
    @Environment(AppStore.self) private var store
    var chat: ChatModel
    var computer: Computer

    var body: some View {
        let ask = chat.turns.last?.ask
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 10) {
                AgentMark(kind: chat.agent, size: 26)
                Text("\(chat.agent.name) wants to run").font(.title3.weight(.semibold))
            }
            Text(ask?.cmd ?? "")
                .font(.system(.subheadline, design: .monospaced))
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(14)
                .background(RoundedRectangle(cornerRadius: 16).fill(Color(.secondarySystemFill).opacity(0.7)))
                .padding(.top, 16).padding(.bottom, 10)
            Text(ask?.d ?? "").font(.subheadline).foregroundStyle(.secondary)
            Spacer(minLength: 18)
            Button { store.decide(chat.id, .once) } label: { Text("Allow Once").frame(maxWidth: .infinity) }
                .buttonStyle(.glassProminent).controlSize(.large)
            if chat.canAllowAlways {
                Button { store.decide(chat.id, .always) } label: { Text("Always Allow").frame(maxWidth: .infinity) }
                    .buttonStyle(.glass).controlSize(.large).padding(.top, 8)
            }
            Button { store.decide(chat.id, .deny) } label: { Text("Don’t Allow").frame(maxWidth: .infinity) }
                .buttonStyle(.glass).tint(.primary).controlSize(.large).padding(.top, 8)
        }
        .padding(.horizontal, 24).padding(.top, 28).padding(.bottom, 16)
    }
}

private struct AgentPicker: View {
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

private struct AttachSheet: View {
    @Environment(\.dismiss) private var dismiss
    var computer: Computer
    var add: (String) -> Void
    @State private var photo: PhotosPickerItem?
    @State private var importing = false

    var body: some View {
        NavigationStack {
            List {
                PhotosPicker(selection: $photo, matching: .images) { Label("Photo Library", systemImage: "photo.on.rectangle") }
                Button { add("IMG_\(Int.random(in: 1000...9999)).jpg"); dismiss() } label: { Label("Take Photo", systemImage: "camera") }
                Button { add("README.md"); dismiss() } label: { Label("A File on \(computer.name)", systemImage: "folder") }
                Button { importing = true } label: { Label("A File on This iPhone", systemImage: "iphone") }
            }
            .navigationTitle("Attach")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button { dismiss() } label: { Image(systemName: "xmark") } } }
            .onChange(of: photo) { _, p in if p != nil { add("Photo.jpg"); dismiss() } }
            .fileImporter(isPresented: $importing, allowedContentTypes: [.item]) { r in
                if case .success(let url) = r { add(url.lastPathComponent); dismiss() }
            }
        }
    }
}

/// "Worked for …" opened: four lanes of where the time went, or the same as a list.
private struct TimelineSheet: View {
    var turn: Turn?
    @State private var asList = false
    private let lanes = [("think", "Thinking"), ("explore", "Reading"), ("run", "Running"), ("edit", "Editing")]

    var body: some View {
        NavigationStack {
            let spans = turn?.tl ?? []
            let total = max(spans.last?.end ?? 1, 1)
            List {
                Picker("View", selection: $asList) { Text("Lanes").tag(false); Text("List").tag(true) }
                    .pickerStyle(.segmented).listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                if asList {
                    ForEach(Array(spans.enumerated()), id: \.offset) { _, s in
                        HStack {
                            Circle().fill(Ribbon.colors[s.kind] ?? .gray).frame(width: 8, height: 8)
                            Text(s.label.isEmpty ? s.kind.capitalized : s.label).lineLimit(1)
                            Spacer()
                            Text(fmtSeconds(((s.end - s.start) * 10).rounded() / 10)).foregroundStyle(.secondary).monospacedDigit()
                        }
                    }
                } else {
                    ForEach(lanes.indices, id: \.self) { li in
                        let kind = lanes[li].0, name = lanes[li].1
                        let mine = spans.filter { $0.kind == kind }
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Text(name).font(.subheadline.weight(.medium))
                                Spacer()
                                Text(fmtSeconds((mine.reduce(0) { $0 + $1.end - $1.start } * 10).rounded() / 10)).font(.subheadline).foregroundStyle(.secondary).monospacedDigit()
                            }
                            GeometryReader { geo in
                                ZStack(alignment: .leading) {
                                    Capsule().fill(Color(.secondarySystemFill)).frame(height: 8)
                                    ForEach(Array(mine.enumerated()), id: \.offset) { _, s in
                                        Capsule().fill(Ribbon.colors[kind] ?? .gray)
                                            .frame(width: max(3, geo.size.width * (s.end - s.start) / total), height: 8)
                                            .offset(x: geo.size.width * s.start / total)
                                    }
                                }
                            }
                            .frame(height: 8)
                        }
                        .padding(.vertical, 4)
                    }
                }
            }
            .navigationTitle(turn?.worked.map { "Worked for \(fmtSeconds($0))" } ?? "Working")
            .navigationBarTitleDisplayMode(.inline)
        }
    }
}
