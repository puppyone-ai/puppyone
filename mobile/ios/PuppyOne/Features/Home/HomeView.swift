import SwiftUI

/// Home (v6, the look learnt from Codex): a greeting that says what needs you, the asks as a stacked card with
/// Allow right on it, then all your computers (cloud and your own) in one rounded group, a line each. The box at the
/// bottom searches. Your avatar (Settings) top left, a new chat top right. Tap a computer to go into it
/// (`ComputerPage`); Back comes here.
struct HomeView: View {
    @Environment(AppStore.self) private var store
    @State private var query = ""
    @FocusState private var searching: Bool

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("HomeView")
        #endif
        Group {
            if !query.isEmpty {
                List { SearchResults(query: query) }.listStyle(.insetGrouped).scrollContentBackground(.hidden)
            } else {
                ScrollView {
                    VStack(alignment: .leading, spacing: 0) {
                        Greeting()
                        if store.directory.computers.isEmpty {
                            EmptyHome()
                        } else {
                            AsksStack()
                            Text("Computers").font(PO.note.weight(.medium)).foregroundStyle(PO.subtle)
                                .padding(.horizontal, 24).padding(.top, 22).padding(.bottom, 8)
                            ComputersGroup().opacity(store.account?.state == .offline ? 0.55 : 1)
                        }
                    }
                    .padding(.bottom, 24)
                }
                .scrollDismissesKeyboard(.interactively)
            }
        }
        .scrollIndicators(.hidden)
        .background(PO.canvas)
        .refreshable { store.reload() }
        .navigationTitle("Computers")
        .navigationBarTitleDisplayMode(.inline)
        .safeAreaInset(edge: .bottom) {
            ComposerBar(text: $query, placeholder: String(localized: "Search chats and computers"), typing: $searching,
                        identifier: "home-search", leading: Button { searching = true } label: {
                            Image(systemName: "magnifyingglass").font(.system(size: 18)).foregroundStyle(PO.ink)
                        }.accessibilityLabel("Search"),
                        canSend: false, send: {}, sends: false) { EmptyView() }
        }
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                Button { store.navigator.path.append(.settings) } label: { Avatar(name: store.user.name, size: 30) }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Settings")
                    .accessibilityIdentifier("home-settings")
            }
            // The greeting says where you are; the bar keeps only its two buttons.
            ToolbarItem(placement: .principal) { Color.clear.frame(width: 1, height: 1).accessibilityHidden(true) }
            ToolbarItem(placement: .topBarTrailing) {
                Button { store.navigator.showNewChat = true } label: { Image(systemName: "square.and.pencil") }
                    .accessibilityLabel("New chat")
                    .accessibilityIdentifier("home-new-chat")
            }
        }
    }
}

/// Two lines: hello in ink, then in grey what needs you (or what's going on, or that this is how they were).
private struct Greeting: View {
    @Environment(AppStore.self) private var store

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(hello).foregroundStyle(PO.ink)
            Text(news).foregroundStyle(PO.subtle)
        }
        .font(PO.hero)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 24).padding(.top, 14)
        .accessibilityElement(children: .combine)
    }

    private var hello: String {
        let name = store.user.name
        let h = Calendar.current.component(.hour, from: .now)
        if store.directory.computers.isEmpty && store.loadState == .ready {
            return name.isEmpty ? String(localized: "Welcome") : String(localized: "Welcome, \(name)")
        }
        let part = h >= 5 && h < 12 ? String(localized: "Good morning") : h >= 12 && h < 18 ? String(localized: "Good afternoon") : String(localized: "Good evening")
        return name.isEmpty ? part : "\(part), \(name)"
    }

    private var news: String {
        let computers = store.directory.computers
        if store.account?.state == .offline {
            return store.directory.syncedAt.map { String(localized: "No connection. As they were at \($0.formatted(date: .omitted, time: .shortened)).") }
                ?? String(localized: "No connection.")
        }
        if case .failed = store.loadState { return String(localized: "Couldn’t load your computers.") }
        if store.loadState != .ready { return String(localized: "Getting your computers…") }
        if computers.isEmpty { return String(localized: "Where should your Agents work?") }
        let asks = store.asks.count
        if asks > 0 { return asks == 1 ? String(localized: "1 thing needs you.") : String(localized: "\(asks) things need you.") }
        let working = store.directory.allChats.filter { $0.st == .working }.count
        if working > 0 { return working == 1 ? String(localized: "1 Agent is working.") : String(localized: "\(working) Agents are working.") }
        return computers.count == 1 ? String(localized: "Your Agents are on 1 computer.") : String(localized: "Your Agents are on \(computers.count) computers.")
    }
}

/// What waits for you: the newest as a card with Allow on it, the others peeking under it; tap them to see all.
private struct AsksStack: View {
    @Environment(AppStore.self) private var store
    @State private var all = false

    var body: some View {
        let asks = store.asks
        if !asks.isEmpty {
            VStack(spacing: 10) {
                if all || asks.count == 1 {
                    ForEach(asks, id: \.id) { ask in StackedCard { AskCard(chat: ask) } }
                } else {
                    StackedCard(depth: min(asks.count - 1, 2)) { AskCard(chat: asks[0]) }
                    Button { withAnimation(.snappy) { all = true } } label: {
                        Text(asks.count == 2 ? "1 more" : "\(asks.count - 1) more").font(PO.note.weight(.medium)).foregroundStyle(PO.muted)
                            .frame(minHeight: 32).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("asks-more")
                }
            }
            .padding(.horizontal, 16).padding(.top, 18)
        }
    }
}

/// One ask: who and what (the chat opens on tap), where and the command, and Allow right here when this phone can
/// decide it (bound to the request shown, so a newer one is never allowed by mistake). Otherwise Review.
private struct AskCard: View {
    @Environment(AppStore.self) private var store
    var chat: ChatModel

    var body: some View {
        let computer = store.directory.computer(chat.c)?.name ?? ""
        let command = chat.turns.last?.ask?.cmd
        HStack(spacing: 12) {
            NavigationLink(value: Route.chat(chat.id)) {
                HStack(spacing: 14) {
                    AgentMark(kind: chat.agent, size: 24)
                        .frame(width: 46, height: 46)
                        .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(PO.surface2))
                    VStack(alignment: .leading, spacing: 2) {
                        Text(chat.t).font(PO.text.weight(.bold)).foregroundStyle(PO.ink).lineLimit(1)
                        HStack(spacing: 0) {
                            Text(command == nil ? computer : "\(computer) · ").font(PO.note).foregroundStyle(PO.muted)
                                .lineLimit(1).layoutPriority(1)
                            if let command {
                                Text(command).font(PO.mono).foregroundStyle(PO.muted).lineLimit(1)
                            }
                        }
                    }
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("ask-\(chat.id)")
            if store.canDecide(chat.id), let request = chat.approvalId {
                Button { store.decide(chat.id, .once, requestId: request) } label: {
                    Text("Allow").font(PO.note.weight(.semibold)).foregroundStyle(PO.canvas)
                        .padding(.horizontal, 16).frame(height: 36)
                        .background(Capsule().fill(PO.ink))
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("allow-\(chat.id)")
            } else {
                Text("Review").font(PO.note.weight(.semibold)).foregroundStyle(PO.ink)
                    .padding(.horizontal, 12).frame(height: 32)
                    .background(Capsule().fill(PO.surface2))
            }
        }
    }
}

/// Every computer in one rounded group, a line each: the computer, its name, what it is doing.
private struct ComputersGroup: View {
    @Environment(AppStore.self) private var store

    var body: some View {
        let computers = store.directory.computers
        VStack(spacing: 0) {
            ForEach(Array(computers.enumerated()), id: \.element.id) { i, c in
                if i > 0 { Rectangle().fill(PO.divider).frame(height: 1).padding(.leading, 64) }
                ComputerLine(c: c)
            }
            if store.capabilities.createComputer {
                Rectangle().fill(PO.divider).frame(height: 1).padding(.leading, 64)
                AddLine(title: "New cloud computer", route: .newComputer, id: "home-new")
            }
            if !computers.contains(where: { !$0.isCloud }) {
                Rectangle().fill(PO.divider).frame(height: 1).padding(.leading, 64)
                AddLine(title: "Use your own computer", route: .useOwnComputer, id: "home-own")
            }
        }
        .background(RoundedRectangle(cornerRadius: 24, style: .continuous).fill(PO.surface))
        .overlay(RoundedRectangle(cornerRadius: 24, style: .continuous).strokeBorder(PO.edge, lineWidth: 1))
        .clipShape(RoundedRectangle(cornerRadius: 24, style: .continuous))
        .padding(.horizontal, 16)
    }
}

private struct ComputerLine: View {
    @Environment(AppStore.self) private var store
    var c: Computer

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("ComputerTile")
        #endif
        Button { store.navigator.openComputer(c.id) } label: {
            HStack(spacing: 14) {
                BigComputer(c, size: 34, badge: false)
                VStack(alignment: .leading, spacing: 1) {
                    Text(c.name).font(PO.text.weight(.semibold)).foregroundStyle(PO.ink).lineLimit(1)
                    PresenceLine(p: store.directory.presence[c.id] ?? .empty, short: true).font(PO.note)
                }
                Spacer(minLength: 8)
                Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold)).foregroundStyle(PO.subtle)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 60)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressRowStyle())
        .accessibilityIdentifier("computer-\(c.id)")
        .contextMenu {
            Button { store.navigator.startNewChat(c.id, folder: nil) } label: { Label("New Chat", systemImage: "square.and.pencil") }
            Button { store.navigator.openComputer(c.id, tab: .files) } label: { Label("Files", systemImage: "folder") }
            if c.isCloud {
                Button { store.navigator.openComputer(c.id, tab: .screen) } label: { Label("Screen", systemImage: "display") }
            }
        }
    }
}

/// The last lines of the group: a new cloud computer, or your own.
private struct AddLine: View {
    @Environment(AppStore.self) private var store
    var title: LocalizedStringKey
    var route: Route
    var id: String

    var body: some View {
        Button { store.navigator.path.append(route) } label: {
            HStack(spacing: 14) {
                NewComputerSlot(size: 34)
                Text(title).font(PO.text).foregroundStyle(PO.muted)
                Spacer(minLength: 8)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 56)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressRowStyle())
        .accessibilityLabel(title)
        .accessibilityIdentifier(id)
    }
}

/// No computers yet (the greeting asks where your Agents should work): two cards, a cloud computer or your own;
/// while they load, a ring; if they couldn't load, why and Try Again.
private struct EmptyHome: View {
    @Environment(AppStore.self) private var store

    var body: some View {
        if case .failed(let message) = store.loadState {
            Notice(title: nil, text: message, retry: { store.reload() })
        } else if store.loadState != .ready {
            Ring(size: 18).frame(maxWidth: .infinity).padding(.top, 120)
        } else {
            VStack(spacing: 12) {
                if store.capabilities.createComputer {
                    choice(symbol: nil, title: "A cloud computer", note: "Keeps working while your phone is locked", go: "Get", route: .newComputer)
                }
                choice(symbol: "laptopcomputer", title: "Your own computer", note: "Open PuppyOne on your Mac or PC", go: nil, route: .useOwnComputer)
            }
            .padding(.horizontal, 16).padding(.top, 22)
        }
    }

    private func choice(symbol: String?, title: LocalizedStringKey, note: LocalizedStringKey, go: LocalizedStringKey?, route: Route) -> some View {
        Button { store.navigator.path.append(route) } label: {
            StackedCard {
                HStack(spacing: 14) {
                    Group {
                        if let symbol { Image(systemName: symbol).font(.system(size: 20)).foregroundStyle(PO.ink) } else { NewComputerSlot(size: 30) }
                    }
                    .frame(width: 46, height: 46)
                    .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(PO.surface2))
                    VStack(alignment: .leading, spacing: 2) {
                        Text(title).font(PO.text.weight(.bold)).foregroundStyle(PO.ink)
                        Text(note).font(PO.note).foregroundStyle(PO.muted)
                    }
                    Spacer(minLength: 0)
                    if let go {
                        Text(go).font(PO.note.weight(.semibold)).foregroundStyle(PO.canvas)
                            .padding(.horizontal, 16).frame(height: 36).background(Capsule().fill(PO.ink))
                    }
                }
            }
        }
        .buttonStyle(.plain)
    }
}

/// Tiles light up under the finger, like a Home Screen icon.
struct TileStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(RoundedRectangle(cornerRadius: 16, style: .continuous).fill(PO.press).opacity(configuration.isPressed ? 1 : 0))
            .scaleEffect(configuration.isPressed ? 0.97 : 1)
            .animation(.easeOut(duration: 0.15), value: configuration.isPressed)
    }
}
