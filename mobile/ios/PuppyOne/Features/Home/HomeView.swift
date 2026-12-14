import SwiftUI

/// Home: all your computers. Each one shows what is on its screen (or what its Agent is doing); tap one to
/// go into it. Whatever needs you is pinned at the bottom, answerable from here.
struct HomeView: View {
    @Environment(AppStore.self) private var store
    @State private var query = ""

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("HomeView")
        #endif
        Group {
            if !query.isEmpty {
                List { SearchResults(query: query) }.listStyle(.insetGrouped)
            } else if store.directory.computers.isEmpty {
                List { empty }.listStyle(.insetGrouped)
            } else {
                ScrollView { grid }
                    .background(Color(.systemGroupedBackground))
            }
        }
        .refreshable { store.reload() }
        .navigationTitle("Computers")
        .searchable(text: $query, prompt: "Search")
        .safeAreaInset(edge: .bottom) { if query.isEmpty { ApprovalPin() } }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button { store.navigator.path.append(.settings) } label: { Avatar(name: store.user.name, size: 34) }
                    .buttonStyle(.plain)
            }
            DefaultToolbarItem(kind: .search, placement: .bottomBar)
            ToolbarSpacer(.fixed, placement: .bottomBar)
            ToolbarItem(placement: .bottomBar) {
                Button { store.navigator.showNewChat = true } label: { Image(systemName: "square.and.pencil") }
                    .accessibilityLabel("New chat")
            }
        }
    }

    @ViewBuilder private var empty: some View {
        if case .failed(let message) = store.loadState {
            Section {
                VStack(spacing: 8) {
                    Text("Couldn’t load your computers").font(.headline)
                    Text(message).font(.footnote).foregroundStyle(.secondary).multilineTextAlignment(.center).lineLimit(4)
                    Button("Try Again") { store.reload() }.buttonStyle(.bordered).padding(.top, 4)
                }
                .frame(maxWidth: .infinity).padding(.vertical, 24)
                .listRowBackground(Color.clear)
            }
        } else if store.loadState != .ready {
            Section { ProgressView().frame(maxWidth: .infinity).padding(.vertical, 40).listRowBackground(Color.clear) }
        } else {
            EmptyComputers()
        }
    }

    private var grid: some View {
        let cloud = store.directory.computers.filter(\.isCloud)
        let own = store.directory.computers.filter { !$0.isCloud }
        let columns = Array(repeating: GridItem(.flexible(), spacing: 6), count: 3)
        return VStack(alignment: .leading, spacing: 0) {
            GroupHeader(title: "In the Cloud")
            LazyVGrid(columns: columns, spacing: 6) {
                ForEach(cloud) { ComputerTile(c: $0) }
                if store.capabilities.createComputer {
                    AddTile(title: "New", route: .newComputer)
                }
            }
            .padding(.horizontal, 12)
            GroupHeader(title: "Your Own")
            LazyVGrid(columns: columns, spacing: 6) {
                ForEach(own) { ComputerTile(c: $0) }
                if own.isEmpty { AddTile(title: "Add Yours", route: .useOwnComputer) }
            }
            .padding(.horizontal, 12)
        }
        .padding(.bottom, 24)
    }
}

private struct GroupHeader: View {
    var title: LocalizedStringKey
    var body: some View {
        Text(title).font(.subheadline.weight(.semibold)).foregroundStyle(.secondary)
            .padding(.horizontal, 24).padding(.top, 14).padding(.bottom, 4)
    }
}

/// One computer on Home: the object itself, its name, and one short line.
private struct ComputerTile: View {
    @Environment(AppStore.self) private var store
    @Environment(\.zoomSpace) private var zoom
    var c: Computer

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("ComputerTile")
        #endif
        NavigationLink(value: Route.computer(c.id)) {
            VStack(spacing: 2) {
                BigComputer(c, size: 92)
                    .zoomSource(c.id, in: zoom)
                Text(c.name).font(.subheadline.weight(.semibold)).foregroundStyle(.primary).lineLimit(1)
                    .padding(.top, 2)
                PresenceLine(p: store.directory.presence[c.id] ?? .empty, short: true).font(.footnote)
            }
            .padding(.top, 8).padding(.bottom, 12).padding(.horizontal, 4)
            .frame(maxWidth: .infinity)
            .contentShape(RoundedRectangle(cornerRadius: 24, style: .continuous))
        }
        .buttonStyle(TileStyle())
        .accessibilityIdentifier("computer-\(c.id)")
        .contextMenu {
            Button { store.navigator.startNewChat(c.id, folder: nil) } label: { Label("New Chat", systemImage: "square.and.pencil") }
            Button { store.navigator.openComputerDetails(c.id, tab: .files) } label: { Label("Files", systemImage: "folder") }
            if c.isCloud {
                Button { store.navigator.openComputerDetails(c.id, tab: .screen) } label: { Label("Screen", systemImage: "play.display") }
            }
        }
    }
}

/// The free place after the computers: get a new one.
private struct AddTile: View {
    @Environment(AppStore.self) private var store
    @Environment(\.zoomSpace) private var zoom
    var title: LocalizedStringKey
    var route: Route

    var body: some View {
        Button { store.navigator.path.append(route) } label: {
            VStack(spacing: 2) {
                NewComputerSlot(size: 92)
                    // A computer's page zooms back here from its empty last place.
                    .zoomSource(route == .newComputer ? ComputerPage.newPage : "", in: route == .newComputer ? zoom : nil)
                Text(title).font(.subheadline.weight(.semibold)).foregroundStyle(Color.accentColor).padding(.top, 2)
                Text(" ").font(.footnote)
            }
            .padding(.top, 8).padding(.bottom, 12).padding(.horizontal, 4)
            .frame(maxWidth: .infinity)
            .contentShape(RoundedRectangle(cornerRadius: 24, style: .continuous))
        }
        .buttonStyle(TileStyle())
    }
}

/// Tiles light up under the finger, like a Home Screen icon.
struct TileStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(RoundedRectangle(cornerRadius: 24, style: .continuous).fill(Color(.tertiarySystemFill)).opacity(configuration.isPressed ? 1 : 0))
            .scaleEffect(configuration.isPressed ? 0.97 : 1)
            .animation(.easeOut(duration: 0.15), value: configuration.isPressed)
    }
}

/// Whatever needs you, pinned above the bottom bar: answer it here, or tap through to the chat.
struct ApprovalPin: View {
    @Environment(AppStore.self) private var store
    var on: String?

    var body: some View {
        if let hit = approvalHit, let chatId = hit.presence.chatId, let agent = hit.presence.agent {
            let c = hit.computer
            Button { store.navigator.path.append(.chat(chatId)) } label: {
                HStack(spacing: 10) {
                    AgentMark(kind: agent, size: 24)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(on == nil ? "\(agent.name) · \(c.name)" : "\(agent.name) wants to run").font(.subheadline.weight(.semibold)).lineLimit(1)
                        Text(hit.presence.approvalCommand ?? hit.presence.chatTitle ?? "").font(.footnote.monospaced()).foregroundStyle(.secondary).lineLimit(1)
                    }
                    Spacer(minLength: 8)
                    if hit.presence.canDecideApproval, let request = store.directory.chat(chatId)?.approvalId {
                        Button { store.decide(chatId, .once, requestId: request) } label: { Text("Allow").frame(width: 62) }
                            .buttonStyle(.glassProminent)
                    } else {
                        Text("Review").font(.subheadline.weight(.semibold)).foregroundStyle(Color.accentColor)
                    }
                }
                .padding(.leading, 16).padding(.trailing, 11)
                .frame(height: 62)
                .contentShape(Capsule())
            }
            .buttonStyle(.plain)
            .glassEffect(.regular.interactive(), in: .capsule)
            .padding(.horizontal, 12)
            .padding(.bottom, 6)
            .transition(.move(edge: .bottom).combined(with: .opacity))
        }
    }

    private var approvalHit: (computer: Computer, presence: Presence)? {
        if let on {
            guard let c = store.directory.computer(on), let p = store.directory.presence[on], p.tone == .need else { return nil }
            return (c, p)
        }
        for c in store.directory.computers {
            if let p = store.directory.presence[c.id], p.tone == .need { return (c, p) }
        }
        return nil
    }
}

struct ChatRow: View {
    var chat: ChatModel
    var dim = false

    var body: some View {
        HStack(spacing: 14) {
            AgentMark(kind: chat.agent, size: 20).opacity(dim ? 0.5 : 1)
            Text(chat.t).lineLimit(1).foregroundStyle(dim ? .secondary : .primary)
            Spacer(minLength: 8)
            switch chat.st {
            case .working: ProgressView()
            case .approval:
                HStack(spacing: 6) {
                    Circle().fill(Color.accentColor).frame(width: 8, height: 8)
                    Text("Needs you")
                }
                .font(.subheadline).foregroundStyle(Color.accentColor)
            case .queued: Text("Waiting").font(.subheadline).foregroundStyle(.secondary)
            default: Text(chat.tm).font(.subheadline).foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 4)
    }
}

/// Chats and files, in two sections.
private struct SearchResults: View {
    @Environment(AppStore.self) private var store
    var query: String

    var body: some View {
        let q = query.lowercased()
        let chats = store.directory.allChats.filter { $0.t.lowercased().contains(q) || $0.turns.contains { $0.u.lowercased().contains(q) } }
        let files = store.directory.computers.flatMap { c in flatten(c.id, store.rootFolders(c.id), []).filter { $0.node.n.lowercased().contains(q) } }
        Section("Chats") {
            if chats.isEmpty { Text("No chats").foregroundStyle(.secondary) }
            ForEach(chats) { ch in NavigationLink(value: Route.chat(ch.id)) { ChatRow(chat: ch) } }
        }
        Section("Files") {
            if files.isEmpty { Text("No files").foregroundStyle(.secondary) }
            ForEach(files, id: \.key) { f in
                NavigationLink(value: f.node.isFolder ? Route.folder(f.cid, f.path) : Route.file(f.cid, f.path)) {
                    HStack(spacing: 12) {
                        FileTile(kind: FileItem(sample: f.node).kind, size: 28)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(f.node.n)
                            Text("\(store.directory.computer(f.cid)?.name ?? "") · \(f.path.dropLast().joined(separator: "/"))").font(.footnote).foregroundStyle(.secondary)
                        }
                    }
                }
            }
        }
    }

    struct Hit {
        var cid: String
        var path: [String]
        var node: FileNode
        var key: String { cid + ":" + path.joined(separator: "/") }
    }
    private func flatten(_ cid: String, _ nodes: [FileNode], _ base: [String]) -> [Hit] {
        nodes.flatMap { n in [Hit(cid: cid, path: base + [n.n], node: n)] + flatten(cid, n.kids ?? [], base + [n.n]) }
    }
}

private struct EmptyComputers: View {
    @Environment(AppStore.self) private var store
    var body: some View {
        Section {
            VStack(spacing: 8) {
                Text("Where should your Agents work?").font(.title3.weight(.semibold))
                Text("Pick one. You can add more later.").foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity).padding(.vertical, 24)
            .listRowBackground(Color.clear)
        }
        Section {
            if store.capabilities.createComputer {
                Button { store.navigator.path.append(.newComputer) } label: {
                    Label {
                        VStack(alignment: .leading) {
                            Text("A new cloud computer")
                            Text("Keeps working when your phone is locked").font(.footnote).foregroundStyle(.secondary)
                        }
                    } icon: { Image(systemName: "cloud") }
                }
            }
            Button { store.navigator.path.append(.useOwnComputer) } label: {
                Label {
                    VStack(alignment: .leading) {
                        Text("Your own computer")
                        Text("Open PuppyOne on your Mac or PC").font(.footnote).foregroundStyle(.secondary)
                    }
                } icon: { Image(systemName: "laptopcomputer") }
            }
        }
    }
}

/// First launch: one way in. The sign-in page itself offers Apple, Google, GitHub and email, as on desktop.
struct WelcomeView: View {
    @Environment(AppStore.self) private var store
    var body: some View {
        let state = store.account?.state
        VStack(spacing: 14) {
            Spacer()
            Image("AppIconImage").resizable().frame(width: 96, height: 96).clipShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
            Text("PuppyOne").font(.largeTitle.weight(.bold))
            Text("Your Agents, on all your computers").foregroundStyle(.secondary)
            Spacer()
            if let error = store.startError ?? store.account?.error {
                Text(error).font(.footnote).foregroundStyle(.secondary).multilineTextAlignment(.center)
            }
            if state == .signingIn {
                HStack(spacing: 10) {
                    ProgressView()
                    Text("Finish signing in on the page that opened")
                }
                .font(.subheadline).foregroundStyle(.secondary)
                Button("Cancel") { store.cancelSignIn() }.controlSize(.large)
            } else {
                Button { store.signIn() } label: { Text("Sign In").frame(maxWidth: .infinity) }
                    .buttonStyle(.glassProminent).controlSize(.large)
                    .disabled(store.startError != nil || state == .blocked)
            }
            Text("By continuing you agree to the Terms and Privacy Policy.").font(.footnote).foregroundStyle(.secondary).padding(.top, 6)
        }
        .padding(24)
    }
}
