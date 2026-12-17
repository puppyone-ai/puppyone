import SwiftUI

/// Home (v7): Codex's greeting and stacked asks card, with PuppyOne's computers standing big in a grid
/// (their screens on, shadow underneath, an amber dot on the ones that need you) and a single New tile at
/// the end. The box at the bottom searches. Your avatar (Settings) top left, a new chat top right. Tap a
/// computer to go into it (`ComputerPage`); Back comes here.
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
                        if store.directory.personalFailed {
                            Button("Couldn’t refresh personal computers. Retry") { store.refreshPersonal() }
                                .font(PO.note).foregroundStyle(PO.muted).padding(.horizontal, 24).frame(minHeight: 44)
                                .accessibilityIdentifier("retry-computers")
                        }
                        if store.directory.computers.isEmpty {
                            EmptyHome()
                        } else {
                            AsksStack()
                            Text("Computers").font(PO.note.weight(.medium)).foregroundStyle(PO.subtle)
                                .padding(.horizontal, 24).padding(.top, 22).padding(.bottom, 6)
                            ComputersGrid().opacity(store.account?.state == .offline ? 0.55 : 1)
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
        if computers.isEmpty { return String(localized: "Get your Agents a computer.") }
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

/// Every computer standing in a grid, big, its screen on, on its own shadow; one New tile at the end.
private struct ComputersGrid: View {
    @Environment(AppStore.self) private var store
    @Environment(\.dynamicTypeSize) private var typeSize

    private enum Cell: Identifiable {
        case computer(Computer)
        case add
        case spacer(Int)

        var id: String {
            switch self {
            case .computer(let c): c.id
            case .add: "+new"
            case .spacer(let i): "spacer-\(i)"
            }
        }
    }

    var body: some View {
        let cols = typeSize.isAccessibilitySize ? 2 : 3
        let cells: [Cell] = store.directory.computers.map { .computer($0) } + [.add]
        let rows = stride(from: 0, to: cells.count, by: cols).map { start -> [Cell] in
            var slice = Array(cells[start..<min(start + cols, cells.count)])
            while slice.count < cols { slice.append(.spacer(start + slice.count)) }
            return slice
        }
        VStack(spacing: 4) {
            ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                HStack(alignment: .top, spacing: 4) {
                    ForEach(row) { cell in
                        switch cell {
                        case .computer(let c): ComputerTile(c: c)
                        case .add: NewTile()
                        case .spacer: Color.clear.frame(maxWidth: .infinity)
                        }
                    }
                }
            }
        }
        .padding(.horizontal, 10)
    }
}

private struct ComputerTile: View {
    @Environment(AppStore.self) private var store
    var c: Computer

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("ComputerTile")
        #endif
        let p = store.directory.presence[c.id] ?? .empty
        Button { store.navigator.openComputer(c.id) } label: {
            VStack(spacing: 0) {
                BigComputer(c, size: 72, face: .auto, badge: true)
                    .allowsHitTesting(false)
                Text(c.name)
                    .font(PO.text.weight(.semibold))
                    .foregroundStyle(PO.ink)
                    .lineLimit(1)
                    .padding(.top, 6)
                PresenceLine(p: p, short: true)
                    .font(PO.note)
                    .foregroundStyle(PO.subtle)
                    .padding(.top, 1)
            }
            .padding(.horizontal, 4)
            .padding(.top, 8)
            .padding(.bottom, 10)
            .frame(maxWidth: .infinity)
            .contentShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
        }
        .buttonStyle(TileStyle())
        .accessibilityIdentifier("computer-\(c.id)")
        .contextMenu {
            if c.canStartChat {
                Button { store.navigator.startNewChat(c.id, folder: nil) } label: { Label("New Chat", systemImage: "square.and.pencil") }
            }
            Button { store.navigator.openComputer(c.id, tab: .files) } label: { Label("Files", systemImage: "folder") }
            if c.hasScreenRoute {
                Button { store.navigator.openComputer(c.id, tab: .screen) } label: { Label("Screen", systemImage: "display") }
            }
        }
    }
}

/// The single way to add a computer on Home: opens the new-computer page (which offers a quiet line for
/// your own Mac or PC, so Home never asks you to pick between two CTAs).
private struct NewTile: View {
    @Environment(AppStore.self) private var store

    var body: some View {
        let route: Route = store.capabilities.createComputer ? .newComputer : .useOwnComputer
        Button { store.navigator.path.append(route) } label: {
            VStack(spacing: 0) {
                NewComputerSlot(size: 72)
                Text("New")
                    .font(PO.text.weight(.medium))
                    .foregroundStyle(PO.muted)
                    .lineLimit(1)
                    .padding(.top, 6)
                Text(" ")
                    .font(PO.note)
                    .padding(.top, 1)
                    .accessibilityHidden(true)
            }
            .padding(.horizontal, 4)
            .padding(.top, 8)
            .padding(.bottom, 10)
            .frame(maxWidth: .infinity)
            .contentShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
        }
        .buttonStyle(TileStyle())
        .accessibilityLabel("New Computer")
        .accessibilityIdentifier("home-new")
    }
}

/// No computers yet: one card to get your first computer, plus a quiet line for your own Mac or PC;
/// while they load, a six-tile grid skeleton; if they couldn't load, why and Try Again.
private struct EmptyHome: View {
    @Environment(AppStore.self) private var store

    var body: some View {
        if case .failed(let message) = store.loadState {
            Notice(title: nil, text: message, retry: { store.reload() })
        } else if store.loadState != .ready {
            VStack(alignment: .leading, spacing: 0) {
                Text("Computers").font(PO.note.weight(.medium)).foregroundStyle(PO.subtle)
                    .padding(.horizontal, 24).padding(.top, 22).padding(.bottom, 6)
                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 4), count: 3), spacing: 4) {
                    ForEach(0..<6, id: \.self) { _ in
                        VStack(spacing: 0) {
                            RoundedRectangle(cornerRadius: 14, style: .continuous).fill(PO.surface2)
                                .frame(width: 72, height: 62).padding(.top, 6)
                            RoundedRectangle(cornerRadius: 6, style: .continuous).fill(PO.surface2)
                                .frame(width: 70, height: 12).padding(.top, 10)
                            RoundedRectangle(cornerRadius: 6, style: .continuous).fill(PO.surface2)
                                .frame(width: 44, height: 12).padding(.top, 6)
                        }
                        .padding(.vertical, 10)
                    }
                }
                .padding(.horizontal, 10)
                .accessibilityHidden(true)
            }
        } else {
            let route: Route = store.capabilities.createComputer ? .newComputer : .useOwnComputer
            VStack(spacing: 16) {
                Button { store.navigator.path.append(route) } label: {
                    StackedCard {
                        HStack(spacing: 14) {
                            NewComputerSlot(size: 30)
                                .frame(width: 46, height: 46)
                                .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(PO.surface2))
                            VStack(alignment: .leading, spacing: 2) {
                                Text("Get your first computer").font(PO.text.weight(.bold)).foregroundStyle(PO.ink)
                                Text("Keeps working while your phone is locked").font(PO.note).foregroundStyle(PO.muted).lineLimit(1)
                            }
                            Spacer(minLength: 0)
                            Text("Get").font(PO.note.weight(.semibold)).foregroundStyle(PO.canvas)
                                .padding(.horizontal, 16).frame(height: 36).background(Capsule().fill(PO.ink))
                        }
                    }
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("home-new")

                Button { store.navigator.path.append(.useOwnComputer) } label: {
                    Text("Sign in to PuppyOne on your Mac or PC and enable computer access.")
                        .font(PO.note)
                        .foregroundStyle(PO.subtle)
                        .multilineTextAlignment(.center)
                        .padding(.horizontal, 14)
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("home-own")
            }
            .padding(.horizontal, 16).padding(.top, 22)
        }
    }
}

/// Tiles light up under the finger, like a Home Screen icon.
struct TileStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(RoundedRectangle(cornerRadius: 18, style: .continuous).fill(configuration.isPressed ? PO.press : .clear))
            .contentShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
    }
}
