import SwiftUI

/// A computer, opened from Home (v7: Codex's structure, PuppyOne's look). The bar: Back (Home) with the count
/// of what waits elsewhere, this computer's name in the middle (tap, or pull the page down, to see the others),
/// its settings. Every tab opens with the same thin strip (what it shows, and one quiet action). At the bottom,
/// one box doing what the tab is for (with the Agent's mark on Chats and Screen) above our minimal tab glyphs.
struct ComputerPage: View {
    @Environment(AppStore.self) private var store
    let cid: String
    /// The other computers, showing above the page.
    @State private var others = false
    /// A pull that showed them must let the page settle before another can.
    @State private var pullArmed = true
    @State private var typing = false
    /// A suggestion tapped on an empty computer, for the box.
    @State private var prefill: String?
    @State private var filesQuery = ""
    @State private var instruction = ""
    /// The Agent the last word from Screen went to ("Sent to Claude Code").
    @State private var sentTo: String?
    @State private var fullScreen = false
    @FocusState private var boxFocus: Bool

    /// Where the page is scrolled, kept to what the page reacts to so scrolling doesn't redraw it.
    private struct Scroll: Equatable {
        var pulled = false
        var settled = true
    }

    var body: some View {
        if let c = store.directory.computer(cid) {
            let tabs = ComputerTab.tabs(for: c)
            let tab = current(in: tabs)
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    if others {
                        ComputerSwitcher(current: cid) { pick($0) }
                            .transition(.move(edge: .top).combined(with: .opacity))
                    }
                    switch tab {
                    case .chats:
                        ComputerChatList(c: c, folder: chatFolder(for: c), pickFolder: { store.navigator.chatFolder[c.id] = $0 }) {
                            prefill = $0
                        }
                    case .files: ComputerFiles(c: c, query: filesQuery)
                    case .screen: ComputerScreen(c: c, sentTo: sentTo, openFullScreen: { fullScreen = true })
                    }
                }
                .padding(.bottom, 24)
            }
            // Each tab scrolls on its own.
            .id(tab)
            .scrollIndicators(.hidden)
            .scrollBounceBehavior(.always, axes: .vertical)
            .scrollDismissesKeyboard(.interactively)
            .onScrollGeometryChange(for: Scroll.self) { g in
                let y = g.contentOffset.y + g.contentInsets.top
                return Scroll(pulled: y < -72, settled: y > -6)
            } action: { _, s in scrolled(s) }
            .background(PO.canvas)
            .safeAreaInset(edge: .bottom) { bottom(c, tabs: tabs, tab: tab) }
            .sensoryFeedback(.selection, trigger: tab)
            .sensoryFeedback(.impact(weight: .light), trigger: others) { _, now in now }
            .navigationTitle(c.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { toolbar(c) }
            .fullScreenCover(isPresented: $fullScreen) { FullScreenView(cid: cid) }
            .task(id: sentTo) {
                guard sentTo != nil else { return }
                try? await Task.sleep(for: .seconds(4))
                withAnimation { sentTo = nil }
            }
        } else {
            ContentUnavailableView("Computer removed", systemImage: "desktopcomputer")
        }
    }

    /// The box, and under it the tabs (out of the keyboard's way while typing).
    private func bottom(_ c: Computer, tabs: [ComputerTab], tab: ComputerTab) -> some View {
        let editing = typing || boxFocus
        return VStack(spacing: 6) {
            box(c, tab)
            if !editing && tabs.count > 1 {
                ComputerTabBar(tabs: tabs, selection: tab) { select($0) }
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .animation(.snappy, value: editing)
    }

    /// What the box does on each tab.
    @ViewBuilder
    private func box(_ c: Computer, _ tab: ComputerTab) -> some View {
        switch tab {
        case .chats:
            ChatStarter(place: Place(cid: c.id, folder: chatFolder(for: c)), showPlace: false, editing: $typing, prefill: $prefill) { id in
                store.navigator.path.append(.chat(id))
            }
        case .files:
            ComposerBar(text: $filesQuery, placeholder: String(localized: "Search \(store.navigator.filesPath[c.id]?.last ?? c.name)"),
                        typing: $boxFocus, identifier: "files-search", leading: icon("magnifyingglass", label: "Search"),
                        canSend: false, send: {}, sends: false) { EmptyView() }
        case .screen:
            let active = activeChat(on: c)
            let targetAgent = active?.agent ?? screenDefaultAgent(for: c)
            let prompt = active.map { String(localized: "Tell \($0.agent.name) what to do…") }
                ?? String(localized: "Tell \(c.name) what to do…")
            ComposerBar(text: $instruction, placeholder: prompt,
                        typing: $boxFocus, identifier: "screen-box",
                        leading: Button { boxFocus = true } label: { AgentMark(kind: targetAgent, size: 22) }
                            .accessibilityLabel(String(localized: "Tell \(targetAgent.name)")),
                        canSend: !instruction.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, send: { tell(c) },
                        idle: AnyView(Button { fullScreen = true } label: {
                            Image(systemName: "keyboard").font(.system(size: 18)).foregroundStyle(PO.ink)
                        }
                        .accessibilityLabel("Type on \(c.name)")
                        .accessibilityIdentifier("screen-keyboard"))) { EmptyView() }
        }
    }

    private func chatFolder(for c: Computer) -> String? {
        if let saved = store.navigator.chatFolder[c.id], c.folders.contains(saved) { return saved }
        return c.folders.first
    }

    private func activeChat(on c: Computer) -> ChatModel? {
        store.directory.chats(on: c.id).first(where: { $0.st == .working || $0.st == .approval })
    }

    private func screenDefaultAgent(for c: Computer) -> AgentKind {
        let info = store.capabilities.personalAgents ? store.agentsInfo(for: c.id) : nil
        return info?.selectedCli.map { AgentKind(agentId: $0) } ?? .puppy
    }

    /// The box's plain leading icon; it only puts the cursor in the box.
    private func icon(_ symbol: String, label: LocalizedStringKey) -> some View {
        Button { boxFocus = true } label: {
            Image(systemName: symbol).font(.system(size: 18)).foregroundStyle(PO.ink)
        }
        .accessibilityLabel(label)
    }

    @ToolbarContentBuilder
    private func toolbar(_ c: Computer) -> some ToolbarContent {
        let waiting = store.asks(otherThan: cid)
        // Beside the stack's own Back (which keeps the system swipe-back): what waits on the other computers.
        if waiting > 0 {
            ToolbarItem(placement: .topBarLeading) {
                Button { store.navigator.path.removeAll() } label: { AsksBadge(count: waiting) }
                    .accessibilityLabel(waiting == 1 ? String(localized: "1 chat needs you on another computer")
                                                     : String(localized: "\(waiting) chats need you on other computers"))
                    .accessibilityHint("Goes to all your computers")
                    .accessibilityIdentifier("asks-elsewhere")
            }
            .sharedBackgroundVisibility(.hidden)
        }
        ToolbarItem(placement: .principal) {
            ComputerTitle(c: c, othersShown: others, canSwitch: canSwitch) { withAnimation(.snappy) { others.toggle() } }
        }
        .sharedBackgroundVisibility(.hidden)
        ToolbarItem(placement: .topBarTrailing) {
            Button { store.navigator.path.append(.computerSettings(cid)) } label: { Image(systemName: "gearshape") }
                .accessibilityLabel("Settings")
                .accessibilityIdentifier("computer-settings")
        }
    }

    /// A word from the Screen tab goes to the Agent using this computer, so you can steer it while you watch; with
    /// none on it, it starts a chat here (with the Agent this computer last used).
    private func tell(_ c: Computer) {
        let text = instruction.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        instruction = ""
        boxFocus = false
        if let on = activeChat(on: c) {
            store.send(on.id, text: text)
            withAnimation(.snappy) { sentTo = on.agent.name }
            return
        }
        let info = store.capabilities.personalAgents ? store.agentsInfo(for: c.id) : nil
        let cli = info?.selectedCli.flatMap { sel in info?.clis.first { $0.id == sel } }
        let id = store.newChat(on: c.id, folder: chatFolder(for: c), agent: cli.map { AgentKind(agentId: $0.id) } ?? .puppy,
                               model: cli?.selectedModel, effort: cli?.selectedEffort, text: text)
        store.navigator.path.append(.chat(id))
    }

    /// The tab showing: the one last chosen for this computer, its chats otherwise.
    private func current(in tabs: [ComputerTab]) -> ComputerTab {
        let t = store.navigator.computerTab[cid] ?? .chats
        return tabs.contains(t) ? t : .chats
    }

    /// Whether there is anywhere else to go: another computer, or a new one.
    private var canSwitch: Bool {
        store.directory.computers.count > 1 || store.capabilities.createComputer
    }

    private func select(_ t: ComputerTab) {
        others = false
        boxFocus = false
        store.navigator.computerTab[cid] = t
    }

    private func pick(_ id: String) {
        withAnimation(.snappy) { others = false }
        if id == ComputerSwitcher.newComputer {
            store.navigator.path.append(.newComputer)
        } else {
            store.navigator.switchComputer(from: cid, to: id)
        }
    }

    /// Pulling down past the top shows the other computers.
    private func scrolled(_ s: Scroll) {
        if s.pulled && pullArmed && canSwitch && !others {
            pullArmed = false
            withAnimation(.snappy) { others = true }
        }
        if s.settled { pullArmed = true }
    }
}
