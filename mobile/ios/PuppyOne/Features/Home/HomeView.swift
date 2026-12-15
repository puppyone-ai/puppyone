import SwiftUI

/// Home: whatever waits for you on top, each answerable here, then all your computers in one grid (cloud and your
/// own together), each saying what it is doing. Tap one to go into it (`ComputerPage`); Back comes here.
struct HomeView: View {
    @Environment(AppStore.self) private var store
    @State private var query = ""

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("HomeView")
        #endif
        Group {
            if !query.isEmpty {
                List { SearchResults(query: query) }.listStyle(.insetGrouped).scrollContentBackground(.hidden)
            } else if store.directory.computers.isEmpty {
                ScrollView { EmptyHome() }
            } else {
                ScrollView {
                    VStack(alignment: .leading, spacing: 0) {
                        OfflineNote()
                        AsksSection()
                        SectionLabel(title: "Computers")
                        grid.opacity(store.account?.state == .offline ? 0.6 : 1)
                    }
                    .padding(.bottom, 24)
                }
            }
        }
        .scrollIndicators(.hidden)
        .background(PO.canvas)
        .refreshable { store.reload() }
        .navigationTitle("Computers")
        .navigationBarTitleDisplayMode(.inline)
        .searchable(text: $query, prompt: "Search")
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button { store.navigator.path.append(.settings) } label: { Avatar(name: store.user.name, size: 34) }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Settings")
            }
            DefaultToolbarItem(kind: .search, placement: .bottomBar)
            ToolbarSpacer(.fixed, placement: .bottomBar)
            ToolbarItem(placement: .bottomBar) {
                Button { store.navigator.showNewChat = true } label: { Image(systemName: "square.and.pencil") }
                    .accessibilityLabel("New chat")
            }
        }
    }

    private var grid: some View {
        let columns = Array(repeating: GridItem(.flexible(), spacing: 4), count: 3)
        let hasOwn = store.directory.computers.contains { !$0.isCloud }
        return LazyVGrid(columns: columns, spacing: 4) {
            ForEach(store.directory.computers) { ComputerTile(c: $0) }
            if store.capabilities.createComputer { AddTile(title: "New", route: .newComputer) }
            if !hasOwn { AddTile(title: "Add Yours", route: .useOwnComputer) }
        }
        .padding(.horizontal, 12)
    }
}

/// A quiet label over a part of Home.
private struct SectionLabel: View {
    var title: LocalizedStringKey
    var body: some View {
        Text(title).font(PO.text).foregroundStyle(PO.muted)
            .padding(.horizontal, 20).padding(.top, 16).padding(.bottom, 4)
    }
}

/// Without a connection Home shows the computers as they were, and says when that was.
private struct OfflineNote: View {
    @Environment(AppStore.self) private var store
    var body: some View {
        if store.account?.state == .offline {
            HStack(spacing: 10) {
                Image(systemName: "wifi.slash").font(.system(size: 15))
                if let at = store.directory.syncedAt {
                    Text("No connection. This is how they were at \(at.formatted(date: .omitted, time: .shortened)).")
                } else {
                    Text("No connection.")
                }
            }
            .font(PO.text).foregroundStyle(PO.muted)
            .padding(.horizontal, 14).padding(.vertical, 10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(PO.control))
            .padding(.horizontal, 16).padding(.top, 6)
        }
    }
}

/// Every chat waiting for you, newest first. Nothing waits: no room taken.
private struct AsksSection: View {
    @Environment(AppStore.self) private var store
    var body: some View {
        let asks = store.asks
        if !asks.isEmpty {
            HStack(spacing: 6) {
                WaitingDot(size: 7)
                Text("Needs you · \(asks.count)")
            }
            .font(PO.text).foregroundStyle(PO.muted)
            .padding(.horizontal, 16).padding(.top, 8).padding(.bottom, 2)
            VStack(spacing: 0) {
                ForEach(asks, id: \.id) { AskRow(chat: $0) }
            }
        }
    }
}

/// One ask: who and what (the chat opens on tap), where and the command, and Allow right here when this phone can
/// decide it (bound to the request shown, so a newer one is never allowed by mistake). Otherwise Review.
private struct AskRow: View {
    @Environment(AppStore.self) private var store
    var chat: ChatModel

    var body: some View {
        let computer = store.directory.computer(chat.c)?.name ?? ""
        let command = chat.turns.last?.ask?.cmd
        HStack(spacing: 12) {
            NavigationLink(value: Route.chat(chat.id)) {
                HStack(spacing: 12) {
                    AgentMark(kind: chat.agent, size: 22)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(chat.t).font(PO.text).foregroundStyle(PO.ink).lineLimit(1)
                        HStack(spacing: 0) {
                            Text(command == nil ? computer : "\(computer) · ").font(PO.text).foregroundStyle(PO.subtle)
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
                    Text("Allow").font(.system(size: 16, weight: .semibold)).foregroundStyle(PO.canvas)
                        .padding(.horizontal, 16).frame(height: 40)
                        .background(Capsule().fill(PO.ink))
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("allow-\(chat.id)")
            } else {
                Text("Review").font(PO.label).foregroundStyle(PO.muted)
            }
        }
        .padding(.horizontal, 12)
        .frame(minHeight: 64)
        .padding(.horizontal, 8)
    }
}

/// One computer on Home: the object itself, its name, and one short line.
private struct ComputerTile: View {
    @Environment(AppStore.self) private var store
    var c: Computer

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("ComputerTile")
        #endif
        Button { store.navigator.openComputer(c.id) } label: {
            VStack(spacing: 2) {
                BigComputer(c, size: 76)
                Text(c.name).font(.system(size: 16, weight: .semibold)).foregroundStyle(PO.ink).lineLimit(1)
                    .padding(.top, 4)
                PresenceLine(p: store.directory.presence[c.id] ?? .empty, short: true).font(PO.text)
            }
            .padding(.top, 8).padding(.bottom, 10).padding(.horizontal, 4)
            .frame(maxWidth: .infinity)
            .contentShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
        }
        .buttonStyle(TileStyle())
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

/// The free place after the computers: a new cloud computer, or your own.
private struct AddTile: View {
    @Environment(AppStore.self) private var store
    var title: LocalizedStringKey
    var route: Route

    var body: some View {
        Button { store.navigator.path.append(route) } label: {
            VStack(spacing: 2) {
                NewComputerSlot(size: 76)
                Text(title).font(.system(size: 16, weight: .medium)).foregroundStyle(PO.muted).padding(.top, 4)
                Text(" ").font(PO.text)
            }
            .padding(.top, 8).padding(.bottom, 10).padding(.horizontal, 4)
            .frame(maxWidth: .infinity)
            .contentShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
        }
        .buttonStyle(TileStyle())
        .accessibilityLabel(title)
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

/// No computers yet: say so and offer one; while they load, a ring; if they couldn't load, why and Try Again.
private struct EmptyHome: View {
    @Environment(AppStore.self) private var store
    var body: some View {
        if case .failed(let message) = store.loadState {
            Notice(title: "Couldn’t load your computers", text: message, retry: { store.reload() })
        } else if store.loadState != .ready {
            Ring(size: 18).frame(maxWidth: .infinity).padding(.top, 220)
        } else {
            VStack(spacing: 0) {
                NewComputerSlot(size: 104)
                Text("No computers yet").font(PO.title).foregroundStyle(PO.ink).padding(.top, 18)
                Text("A cloud computer keeps working while your phone sleeps.").font(PO.text).foregroundStyle(PO.subtle)
                    .multilineTextAlignment(.center).padding(.top, 4)
                if store.capabilities.createComputer {
                    Button("Get a Cloud Computer") { store.navigator.path.append(.newComputer) }
                        .buttonStyle(InkButtonStyle()).padding(.top, 24)
                }
                Button("Use Your Own Computer") { store.navigator.path.append(.useOwnComputer) }
                    .buttonStyle(QuietButtonStyle()).padding(.top, 12)
            }
            .padding(.horizontal, 40).padding(.top, 140)
            .frame(maxWidth: .infinity)
        }
    }
}
