import SwiftUI
import UIKit

/// A chat, as the board draws it (artifact/ade-mobile/computer-page-own-style/chat-v1). It opens on its newest
/// turn. What you send rises to the top of the screen and the answer grows down under it: the page never chases
/// the Agent. Scrolled up while something new arrives, one "New reply" button appears instead. When the Agent asks
/// before running something, the ask docks where the composer was.
struct ChatView: View {
    let id: String
    @Environment(AppStore.self) private var store
    @State private var sheet: ChatSheet?
    @State private var renaming = false
    @State private var newName = ""
    @State private var confirmDelete = false
    /// Opens on the end through `defaultScrollAnchor` (a starting edge here would keep an offset from the middle of
    /// the zoom-in, when the bars aren't there yet, and push a short chat down the page).
    @State private var position = ScrollPosition()
    @State private var layout = ChatTurnLayout()
    @State private var restoreY: CGFloat?
    /// The height between the bars. Only this is kept from the scroll geometry, so scrolling doesn't redraw the page.
    @State private var visible: CGFloat = 0
    @State private var unseen = false
    /// A turn you just sent, to bring to the top of the screen once the keyboard is down.
    @State private var rising: String?
    /// The turn that fills the screen below it (the one you sent here, or the one being worked on when the chat
    /// opened), so it can sit at the top while its answer grows. A finished chat opens without it, on its end.
    @State private var filling: String?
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
            @Bindable var ch = ch
            let expanded = store.navigator.islandExpanded && c.isCloud
            let asks = ch.st == .approval && ch.activityTurn?.ask != nil && store.canDecide(ch.id)
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if ch.turns.isEmpty, let error = ch.error {
                        // Nothing to hang the error on: it stands where the chat would be.
                        StoppedLine(text: error, action: "Try Again") { store.chats(for: ch.id)?.reopenChat(ch.id) }
                            .padding(.horizontal, 20).padding(.top, 150)
                    } else if ch.turns.isEmpty && store.syncsRemoteHistory && !ch.id.hasPrefix("new-")
                                && !ch.historyLoaded {
                        Ring(size: 18).frame(maxWidth: .infinity).padding(.top, 180)
                    } else if ch.turns.isEmpty {
                        EmptyChat(chat: ch, computer: c).padding(.top, 150)
                    }
                    ForEach(Array(ch.turns.enumerated()), id: \.element.id) { ti, turn in
                        let last = ti == ch.turns.count - 1
                        VStack(alignment: .leading, spacing: 0) {
                            turnView(ch, c, ti, turn, last: last)
                            if last, let error = ch.error {
                                if let retry = turn.retryId, !ch.teammate {
                                    StoppedLine(text: error, action: "Retry") {
                                        store.chats(for: ch.id)?.retryRefused(ch, requestId: retry)
                                    }
                                } else {
                                    StoppedLine(text: error, action: "Refresh") { store.chats(for: ch.id)?.refreshHistory() }
                                }
                            }
                        }
                        // The margins sit on each turn, so the scroll targets span the width (no sideways offset).
                        .padding(.horizontal, 20)
                        // Its own height first, so nothing in it stretches into the space below.
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(minHeight: turn.id == filling ? max(0, visible - 16) : nil, alignment: .top)
                        .onGeometryChange(for: CGRect.self) { $0.frame(in: .named("chat-turns")) } action: { frame in
                            let previous = layout.frames.updateValue(frame, forKey: turn.id)
                            if let target = layout.target, target.id == turn.id, previous?.minY != frame.minY {
                                restoreY = frame.minY + target.distance
                            }
                        }
                        .onDisappear { layout.frames[turn.id] = nil }
                    }
                }
                .scrollTargetLayout()
                .coordinateSpace(name: "chat-turns")
                .padding(.bottom, 16)
            }
            .scrollPosition($position)
            .task(id: restoreY) {
                // A lazy row is measured during the scroll to its ID. Finish that
                // layout pass before applying the offset within the measured row.
                guard let y = restoreY else { return }
                await Task.yield()
                guard !Task.isCancelled, layout.target != nil else { return }
                position.scrollTo(y: y)
            }
            .onScrollPhaseChange { previous, phase, context in
                if phase == .tracking || phase == .interacting { layout.target = nil }
                guard previous != .idle, phase == .idle, store.navigator.path.last == .chat(id) else { return }
                let geometry = context.geometry
                ch.readingOffset = PageMetrics(geometry).atBottom ? nil : geometry.readingPoint
                let y = geometry.readingPoint.y
                let row = layout.frames.first { $0.value.minY <= y && y < $0.value.maxY }
                ch.readingTurn = row.map { ($0.key, y - $0.value.minY) }
            }
            .defaultScrollAnchor(ch.readingOffset == nil ? .bottom : .top, for: .initialOffset)
            // Typing keeps the end above the keyboard; otherwise a growing answer never moves the page.
            .defaultScrollAnchor(typing ? .bottom : .top, for: .sizeChanges)
            .scrollDismissesKeyboard(.interactively)
            .onScrollGeometryChange(for: PageMetrics.self, of: PageMetrics.init) { old, new in
                if visible == 0, new.visible > 0, let point = ch.readingOffset {
                    restore(ch, fallback: point)
                }
                if visible != new.visible { visible = new.visible }
                if new.atBottom {
                    if unseen { unseen = false }
                } else if !unseen, new.content > old.content + 1, new.visible == old.visible, !typing, rising == nil,
                          ch.st == .working || ch.st == .approval || old.atBottom {
                    unseen = true
                }
            }
            .onChange(of: ch.turns.count) { old, new in
                guard new > old else { return }
                if old == 0 {
                    if let point = ch.readingOffset {
                        restore(ch, fallback: point)
                        return
                    }
                    filling = ch.turns.last?.id
                    position.scrollTo(edge: .bottom)
                } else if let turn = ch.turns.last?.id {
                    layout.target = nil
                    // What you sent starts rising at once, while the keyboard slides down.
                    filling = turn
                    withAnimation(.smooth(duration: 0.4)) { position.scrollTo(id: turn, anchor: .top) }
                    rising = turn
                }
            }
            .task(id: rising) {
                // Once the keyboard is down and the page has re-fitted, it is put exactly at the top.
                guard let turn = rising else { return }
                try? await Task.sleep(for: .milliseconds(420))
                withAnimation(.smooth(duration: 0.3)) { position.scrollTo(id: turn, anchor: .top) }
                rising = nil
            }
            .overlay(alignment: .bottom) {
                if unseen {
                    NewReplyButton { withAnimation(.smooth(duration: 0.4)) { position.scrollTo(edge: .bottom) } }
                        .padding(.bottom, 10)
                        .transition(.move(edge: .bottom).combined(with: .opacity))
                }
            }
            .animation(.smooth(duration: 0.25), value: unseen)
            .background(PO.canvas)
            .safeAreaInset(edge: .top) {
                if expanded { ExpandedHeader(chat: ch, computer: c, menu: { menu(ch, c) }) }
            }
            .safeAreaInset(edge: .bottom) {
                VStack(spacing: 8) {
                    StatusBanner(computer: c)
                    if ch.agent != .puppy, let status = store.agentsInfo(for: c.id)?.status {
                        AgentSetupCard(computerId: c.id, status: status)
                            .padding(.horizontal, 12)
                    }
                    if ch.needsAnswer {
                        Text("Open this chat on your computer to answer the Agent’s question.")
                            .font(PO.text).foregroundStyle(PO.muted).padding(.horizontal, 16)
                    }
                    if ch.teammate {
                        Text("This chat is read-only.").font(PO.text).foregroundStyle(PO.muted).padding()
                    } else if asks {
                        ApprovalCard(chat: ch)
                            .transition(.move(edge: .bottom).combined(with: .opacity))
                    } else {
                        Composer(chat: ch, computer: c, draft: $ch.replyDraft, attachments: $ch.replyAttachments, typing: $typing,
                                 attach: { sheet = .attach }, pickModel: { sheet = .agent })
                    }
                }
                .computerBarBackground()
                .animation(.smooth(duration: 0.3), value: asks)
            }
            .sensoryFeedback(trigger: asks) { _, now in now ? .warning : nil }
            .navigationTitle(ch.t)
            .navigationBarTitleDisplayMode(.inline)
            .toolbarVisibility(expanded ? .hidden : .visible, for: .navigationBar)
            .toolbar { toolbar(ch, c) }
            .sheet(item: $sheet) { s in
                switch s {
                case .agent:
                    if c.isPersonalComputer {
                        ServerReplyPicker(chat: ch, registration: c.registration)
                    } else {
                        AgentPicker(chatId: id).presentationDetents([.medium, .large])
                    }
                case .attach: AttachSheet(computer: c) { ch.replyAttachments.append($0) }.presentationDetents([.height(360)])
                }
            }
            .alert("Rename chat", isPresented: $renaming) {
                TextField("Name", text: $newName)
                Button("Cancel", role: .cancel) {}
                Button("Rename") { store.renameChat(id, to: newName) }
            }
            .confirmationDialog("Delete this chat?", isPresented: $confirmDelete, titleVisibility: .visible) {
                Button("Delete Chat", role: .destructive) { store.deleteChat(id) }
            } message: { Text("The chat goes away on every device. Files the Agent changed stay as they are.") }
            .onAppear {
                if ch.st == .working || ch.st == .approval { filling = ch.activityTurn?.id }
                if store.shouldAutoFocusEmptyChat(ch) { typing = true }
            }
            .onDisappear {
                if store.islandChat == nil { store.navigator.islandExpanded = false }
            }
        }
    }

    private func restore(_ chat: ChatModel, fallback: CGPoint) {
        guard let target = chat.readingTurn, chat.turns.contains(where: { $0.id == target.id }) else {
            position.scrollTo(y: fallback.y)
            return
        }
        layout.target = target
        if let frame = layout.frames[target.id] {
            restoreY = frame.minY + target.distance
        } else {
            position.scrollTo(id: target.id, anchor: .top)
        }
    }

    private func turnView(_ ch: ChatModel, _ c: Computer, _ ti: Int, _ turn: Turn, last: Bool) -> some View {
        let live = ch.st == .working && !turn.queued && (turn.live != nil || last && ch.activityTurn?.id == turn.id)
        return TurnView(
            turn: turn,
            index: ti,
            live: live,
            last: last,
            waiting: ch.st == .approval && turn.ask != nil,
            reaching: live ? ch.reaching ?? ((c.status == .asleep || c.status == .waking) ? .waking : nil) : nil,
            agent: ch.agent,
            computerId: c.id,
            computerName: c.name,
            stamp: Turn.stamp(for: turn.startedAt, after: ti > 0 ? ch.turns[ti - 1].startedAt : nil),
            expandedSteps: ch.expandedKeys(forTurn: ti),
            onToggleStep: { key in ch.toggleStep(key) },
            onOpenDiff: { cid, commit, path in store.navigator.path.append(.diff(cid, commit, path)) },
            onRetry: ch.teammate || turn.delivery == .unknown ? nil : { @MainActor in store.send(ch.id, text: turn.u) }
        )
        .equatable()
    }

    @ToolbarContentBuilder
    private func toolbar(_ ch: ChatModel, _ c: Computer) -> some ToolbarContent {
        // Who you're talking to and about what. Tap to change the Agent or its model.
        ToolbarItem(placement: .principal) {
            Button { sheet = .agent } label: {
                HStack(spacing: 7) {
                    AgentMark(kind: ch.agent, size: 18, role: .navigation)
                    Text(ch.t).font(.system(size: 16, weight: .semibold)).foregroundStyle(PO.ink).lineLimit(1)
                }
                .frame(height: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("\(ch.t), \(ch.agent.name)")
            .accessibilityHint("Change the Agent")
            .accessibilityIdentifier("chat-title")
        }
        .sharedBackgroundVisibility(.hidden)
        ToolbarItem(placement: .topBarTrailing) { menu(ch, c) }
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
                if let folder = ch.f {
                    store.navigator.path.append(.folder(c.id, folder.split(separator: "/").map(String.init)))
                } else {
                    store.navigator.selectTab(.files, on: c.id)
                }
            } label: { Label("Show in Files", systemImage: "folder") }
            if c.isCloud {
                Button { withAnimation(.spring(duration: 0.45)) { store.navigator.islandExpanded = true } } label: { Label("Show Screen", systemImage: "display") }
            }
            if !c.isPersonalComputer {
                Button { UIPasteboard.general.string = "https://puppyone.ai/c/\(ch.id)" } label: { Label("Copy Link", systemImage: "link") }
            }
            if store.capabilities.chatEdits {
                Divider()
                Button(role: .destructive) { confirmDelete = true } label: { Label("Delete", systemImage: "trash") }
            }
        } label: { Image(systemName: "ellipsis").foregroundStyle(PO.ink) }
        .accessibilityIdentifier("chat-more")
    }
}

/// Only mounted turns report frames, in content coordinates. Scrolling does not invalidate ChatView.
private final class ChatTurnLayout {
    var frames: [String: CGRect] = [:]
    var target: (id: String, distance: CGFloat)?
}

/// Where the page is: how tall the part between the bars is, how tall the content is, and whether its end shows.
struct PageMetrics: Equatable {
    var visible: CGFloat = 0
    var content: CGFloat = 0
    var atBottom = true

    init() {}

    init(_ g: ScrollGeometry) {
        // The container is already the part between the bars (the insets are outside it); the offset counts
        // from above the top bar.
        visible = g.containerSize.height
        content = g.contentSize.height
        atBottom = g.contentOffset.y + g.contentInsets.top + g.containerSize.height >= g.contentSize.height - 24
    }
}

/// Scrolled up while something new came in below: one quiet button to go to it.
private struct NewReplyButton: View {
    var action: () -> Void
    var body: some View {
        Button(action: action) {
            HStack(spacing: 7) {
                Image(systemName: "arrow.down").font(.system(size: 13, weight: .semibold))
                Text("New reply").font(PO.label)
            }
            .foregroundStyle(PO.ink)
            .padding(.leading, 13).padding(.trailing, 15).frame(height: 38)
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .glassEffect(.regular.interactive(), in: .capsule)
        .accessibilityIdentifier("new-reply")
    }
}

/// The turn stopped: one red line says why, then Retry right there.
private struct StoppedLine: View {
    var text: String
    var action: LocalizedStringKey
    var retry: () -> Void
    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: "exclamationmark.circle").font(.system(size: 16)).foregroundStyle(PO.danger)
                .frame(width: 20).padding(.top, 2)
            VStack(alignment: .leading, spacing: 10) {
                Text(text).font(PO.text).foregroundStyle(PO.ink).lineSpacing(3)
                Button(action, action: retry).buttonStyle(QuietButtonStyle(height: 36))
            }
        }
        .padding(.top, 4).padding(.bottom, 10)
        .accessibilityIdentifier("chat-error")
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
                    Text(chat.t).font(.system(size: 16, weight: .semibold)).foregroundStyle(PO.ink).lineLimit(1)
                    Text("\(computer.name) · \(computer.label(for: chat.folderName))").font(.footnote).foregroundStyle(PO.subtle)
                }
                Spacer()
                menu().buttonStyle(.glass).buttonBorderShape(.circle)
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 4)
        }
    }
}

/// A chat with nothing in it yet: the computer, its name, and who works on it.
private struct EmptyChat: View {
    var chat: ChatModel
    var computer: Computer
    var body: some View {
        VStack(spacing: 0) {
            ComputerMark(computer, size: 72)
            Text(computer.name).font(PO.title).foregroundStyle(PO.ink).padding(.top, 14)
            Text("\(chat.agent.name) works on this computer’s files.").font(PO.text).foregroundStyle(PO.subtle)
                .multilineTextAlignment(.center).padding(.top, 2)
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, 20)
    }
}
