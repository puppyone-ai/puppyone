import SwiftUI

/// The app's root: sign-in, or the stack that starts at your computers.
struct RootView: View {
    @Environment(AppStore.self) private var store
    @Namespace private var zoom

    var body: some View {
        @Bindable var store = store
        Group {
            #if DEBUG
            if ProcessInfo.processInfo.arguments.contains("-PuppyOneMarkdownSample") {
                MarkdownSampleSheet()
            } else if let byoMode = ByoDemoLaunch.mode {
                NewChatSheet(demoOpenAgentMenu: byoMode == "menu")
            } else if store.account?.state == .restoring {
                ProgressView().controlSize(.large)
            } else if !store.signedIn {
                WelcomeView()
            } else {
                mainStack
            }
            #else
            if store.account?.state == .restoring {
                ProgressView().controlSize(.large)
            } else if !store.signedIn {
                WelcomeView()
            } else {
                mainStack
            }
            #endif
        }
        .fullScreenCover(item: $store.signInURL) { url in
            SignInPage(url: url) { store.cancelSignIn() }.ignoresSafeArea()
        }
        .preferredColorScheme(store.appearance == .system ? nil : store.appearance == .dark ? .dark : .light)
    }

    private var mainStack: some View {
        @Bindable var store = store
        return NavigationStack(path: $store.path) {
                    HomeView()
                        .navigationDestination(for: Route.self) { route in
                            switch route {
                            case .chat(let id): ChatView(id: id)
                            case .computer(let cid): ComputerPage(cid: cid)
                            case .computerDetails(let cid): ComputerView(cid: cid, start: store.computerTab[cid] ?? .files)
                            case .folder(let cid, let path):
                                switch store.backend.filesPresentation {
                                case .local: FolderView(cid: cid, path: path)
                                case .remote: CoreFolderView(cid: cid, path: path)
                                }
                            case .file(let cid, let path):
                                switch store.backend.filesPresentation {
                                case .local: FileView(cid: cid, path: path)
                                case .remote: CoreFileView(cid: cid, path: path)
                                }
                            case .commit(let cid, let id):
                                switch store.backend.filesPresentation {
                                case .local: CommitView(cid: cid, id: id)
                                case .remote: CoreVersionView(cid: cid, id: id)
                                }
                            case .diff(let cid, let commit, let path): DiffView(cid: cid, commit: commit, path: path)
                            case .computers: ComputersView()
                            case .newComputer: NewComputerView()
                            case .useOwnComputer: UseOwnComputerView()
                            case .settings: SettingsView()
                            case .terminal(let cid, let folder): TerminalView(cid: cid, folder: folder)
                            }
                        }
                }
                .environment(\.zoomSpace, zoom)
                #if DEBUG
                .task { await openFromLaunchArguments() }
                #endif
                .sheet(isPresented: $store.showNewChat) { NewChatSheet() }
                .overlay(alignment: .top) { IslandScreen() }
                .statusBarHidden(store.islandChat != nil && store.islandExpanded)
    }
}

#if DEBUG
extension RootView {
    /// `-PuppyOneOpen comp:todo,chat:c2` walks into those pages at launch (screenshots without tapping).
    func openFromLaunchArguments() async {
        let args = ProcessInfo.processInfo.arguments
        guard let i = args.firstIndex(of: "-PuppyOneOpen"), i + 1 < args.count else { return }
        try? await Task.sleep(for: .seconds(1.2))
        for step in args[i + 1].split(separator: ",") {
            let kv = step.split(separator: ":", maxSplits: 1).map(String.init)
            guard kv.count == 2 else { continue }
            switch kv[0] {
            case "comp": store.path.append(.computer(kv[1]))
            case "chat": store.path.append(.chat(kv[1]))
            case "files": store.computerTab[kv[1]] = .files; store.path.append(.computerDetails(kv[1]))
            case "screen": store.computerTab[kv[1]] = .screen; store.path.append(.computerDetails(kv[1]))
            case "settings": store.computerTab[kv[1]] = .settings; store.path.append(.computerDetails(kv[1]))
            case "new": store.startNewChat(kv[1], folder: nil)
            default: continue
            }
            try? await Task.sleep(for: .seconds(0.9))
        }
    }
}
#endif

extension EnvironmentValues {
    /// Where Home's computers and their pages meet, so a computer zooms open into its page and back.
    @Entry var zoomSpace: Namespace.ID? = nil
}

extension View {
    /// Home's computer that its page zooms out of.
    @ViewBuilder func zoomSource(_ id: String, in space: Namespace.ID?) -> some View {
        if let space { matchedTransitionSource(id: id, in: space) } else { self }
    }
    /// A computer's page, zooming out of that computer on Home.
    @ViewBuilder func zoomFrom(_ id: String, in space: Namespace.ID?) -> some View {
        if let space { navigationTransition(.zoom(sourceID: id, in: space)) } else { self }
    }
}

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
            } else if store.computers.isEmpty {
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
                Button { store.path.append(.settings) } label: { Avatar(name: store.user.name, size: 34) }
                    .buttonStyle(.plain)
            }
            DefaultToolbarItem(kind: .search, placement: .bottomBar)
            ToolbarSpacer(.fixed, placement: .bottomBar)
            ToolbarItem(placement: .bottomBar) {
                Button { store.showNewChat = true } label: { Image(systemName: "square.and.pencil") }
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
        let cloud = store.computers.filter(\.isCloud), own = store.computers.filter { !$0.isCloud }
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
                PresenceLine(p: store.presence[c.id] ?? .empty, short: true).font(.footnote)
            }
            .padding(.top, 8).padding(.bottom, 12).padding(.horizontal, 4)
            .frame(maxWidth: .infinity)
            .contentShape(RoundedRectangle(cornerRadius: 24, style: .continuous))
        }
        .buttonStyle(TileStyle())
        .contextMenu {
            Button { store.startNewChat(c.id, folder: nil) } label: { Label("New Chat", systemImage: "square.and.pencil") }
            Button { store.computerTab[c.id] = .files; store.path.append(.computerDetails(c.id)) } label: { Label("Files", systemImage: "folder") }
            if c.isCloud {
                Button { store.computerTab[c.id] = .screen; store.path.append(.computerDetails(c.id)) } label: { Label("Screen", systemImage: "play.display") }
            }
        }
    }
}

/// The free place after the computers: get a new one.
private struct AddTile: View {
    @Environment(AppStore.self) private var store
    var title: LocalizedStringKey
    var route: Route

    var body: some View {
        Button { store.path.append(route) } label: {
            VStack(spacing: 2) {
                NewComputerSlot(size: 92)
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
            Button { store.path.append(.chat(chatId)) } label: {
                HStack(spacing: 10) {
                    AgentMark(kind: agent, size: 24)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(on == nil ? "\(agent.name) · \(c.name)" : "\(agent.name) wants to run").font(.subheadline.weight(.semibold)).lineLimit(1)
                        Text(hit.presence.approvalCommand ?? hit.presence.chatTitle ?? "").font(.footnote.monospaced()).foregroundStyle(.secondary).lineLimit(1)
                    }
                    Spacer(minLength: 8)
                    if hit.presence.canDecideApproval {
                        Button { store.decide(chatId, .once) } label: { Text("Allow").frame(width: 62) }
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
            guard let c = store.computer(on), let p = store.presence[on], p.tone == .need else { return nil }
            return (c, p)
        }
        for c in store.computers {
            if let p = store.presence[c.id], p.tone == .need { return (c, p) }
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
                HStack(spacing: 6) { Circle().fill(Color.accentColor).frame(width: 8, height: 8); Text("Needs you") }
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
        let chats = store.allChats.filter { $0.t.lowercased().contains(q) || $0.turns.contains { $0.u.lowercased().contains(q) } }
        let files = store.computers.flatMap { c in flatten(c.id, store.backend.rootFolders(computerId: c.id), []).filter { $0.node.n.lowercased().contains(q) } }
        Section("Chats") {
            if chats.isEmpty { Text("No chats").foregroundStyle(.secondary) }
            ForEach(chats) { ch in NavigationLink(value: Route.chat(ch.id)) { ChatRow(chat: ch) } }
        }
        Section("Files") {
            if files.isEmpty { Text("No files").foregroundStyle(.secondary) }
            ForEach(files, id: \.key) { f in
                NavigationLink(value: f.node.isFolder ? Route.folder(f.cid, f.path) : Route.file(f.cid, f.path)) {
                    HStack(spacing: 12) {
                        FileIcon(node: f.node)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(f.node.n)
                            Text("\(store.computer(f.cid)?.name ?? "") · \(f.path.dropLast().joined(separator: "/"))").font(.footnote).foregroundStyle(.secondary)
                        }
                    }
                }
            }
        }
    }

    struct Hit { var cid: String; var path: [String]; var node: FileNode; var key: String { cid + ":" + path.joined(separator: "/") } }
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
                Button { store.path.append(.newComputer) } label: {
                    Label { VStack(alignment: .leading) { Text("A new cloud computer"); Text("Keeps working when your phone is locked").font(.footnote).foregroundStyle(.secondary) } }
                        icon: { Image(systemName: "cloud") }
                }
            }
            Button { store.path.append(.useOwnComputer) } label: {
                Label { VStack(alignment: .leading) { Text("Your own computer"); Text("Open PuppyOne on your Mac or PC").font(.footnote).foregroundStyle(.secondary) } }
                    icon: { Image(systemName: "laptopcomputer") }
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
                HStack(spacing: 10) { ProgressView(); Text("Finish signing in on the page that opened") }
                    .font(.subheadline).foregroundStyle(.secondary)
                Button("Cancel") { store.cancelSignIn() }.controlSize(.large)
            } else {
                Button { store.backend.signIn() } label: { Text("Sign In").frame(maxWidth: .infinity) }
                    .buttonStyle(.glassProminent).controlSize(.large)
                    .disabled(store.startError != nil || state == .blocked)
            }
            Text("By continuing you agree to the Terms and Privacy Policy.").font(.footnote).foregroundStyle(.secondary).padding(.top, 6)
        }
        .padding(24)
    }
}
