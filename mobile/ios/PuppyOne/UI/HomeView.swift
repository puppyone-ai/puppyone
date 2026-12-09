import SwiftUI

/// The app's root: sign-in, or the stack that starts at the list of computers and their chats.
struct RootView: View {
    @Environment(Store.self) private var store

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
                            case .computer(let cid): ComputerView(cid: cid)
                            case .folder(let cid, let path):
                                if store.isSample { FolderView(cid: cid, path: path) } else { CoreFolderView(cid: cid, path: path) }
                            case .file(let cid, let path):
                                if store.isSample { FileView(cid: cid, path: path) } else { CoreFileView(cid: cid, path: path) }
                            case .commit(let cid, let id):
                                if store.isSample { CommitView(cid: cid, id: id) } else { CoreVersionView(cid: cid, id: id) }
                            case .diff(let cid, let commit, let path): DiffView(cid: cid, commit: commit, path: path)
                            case .computers: ComputersView()
                            case .newComputer: NewComputerView()
                            case .useOwnComputer: UseOwnComputerView()
                            case .settings: SettingsView()
                            case .terminal(let cid, let folder): TerminalView(cid: cid, folder: folder)
                            }
                        }
                }
                .sheet(isPresented: $store.showNewChat) { NewChatSheet() }
                .overlay(alignment: .top) { IslandScreen() }
                .statusBarHidden(store.islandChat != nil && store.islandExpanded)
    }
}

struct HomeView: View {
    @Environment(Store.self) private var store
    @State private var query = ""

    var body: some View {
        List {
            if !query.isEmpty {
                SearchResults(query: query)
            } else if store.computers.isEmpty, case .failed(let message) = store.loadState {
                Section {
                    VStack(spacing: 8) {
                        Text("Couldn’t load your computers").font(.headline)
                        Text(message).font(.footnote).foregroundStyle(.secondary).multilineTextAlignment(.center).lineLimit(4)
                        Button("Try Again") { store.reload() }.buttonStyle(.bordered).padding(.top, 4)
                    }
                    .frame(maxWidth: .infinity).padding(.vertical, 24)
                    .listRowBackground(Color.clear)
                }
            } else if store.computers.isEmpty && !store.isSample && store.loadState != .ready {
                Section { ProgressView().frame(maxWidth: .infinity).padding(.vertical, 40).listRowBackground(Color.clear) }
            } else if store.computers.isEmpty {
                EmptyComputers()
            } else {
                ForEach(store.computers) { c in
                    Section {
                        if !store.folded.contains(c.id) {
                            ForEach(store.chats(on: c.id)) { ch in
                                NavigationLink(value: Route.chat(ch.id)) { ChatRow(chat: ch, dim: c.status == .offline) }
                                    .swipeActions {
                                        Button(role: .destructive) { store.deleteChat(ch.id) } label: { Label("Delete", systemImage: "trash") }
                                    }
                            }
                        }
                    } header: {
                        ComputerHeader(c: c)
                    }
                }
                Section {
                    Button { store.path.append(.computers) } label: { Label("Add a computer", systemImage: "plus") }
                }
            }
        }
        .listStyle(.insetGrouped)
        .refreshable { store.reload() }
        .navigationTitle("Chats")
        .searchable(text: $query, prompt: "Search")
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
}

private struct ComputerHeader: View {
    @Environment(Store.self) private var store
    var c: Computer

    var body: some View {
        let folded = store.folded.contains(c.id)
        HStack(spacing: 10) {
            Button { store.path.append(.computer(c.id)) } label: {
                HStack(spacing: 10) {
                    ComputerMark(c, size: 24, busy: store.isBusy(c.id))
                    Text(c.name).font(.headline).foregroundStyle(.primary).lineLimit(1)
                }
            }
            .buttonStyle(.plain)
            Spacer()
            if c.status != .running && c.status != .online {
                Text(c.status.label).font(.subheadline).foregroundStyle(.secondary)
            }
            Button {
                withAnimation { if folded { store.folded.remove(c.id) } else { store.folded.insert(c.id) } }
            } label: {
                HStack(spacing: 6) {
                    if folded { Text("\(store.chats(on: c.id).count)").font(.subheadline).foregroundStyle(.secondary) }
                    Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(.tertiary)
                        .rotationEffect(.degrees(folded ? 0 : 90))
                }
                .frame(minWidth: 30, minHeight: 30, alignment: .trailing)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
        }
        .textCase(nil)
        .padding(.top, 6)
    }
}

struct ChatRow: View {
    var chat: Chat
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
    @Environment(Store.self) private var store
    var query: String

    var body: some View {
        let q = query.lowercased()
        let chats = store.chats.filter { $0.t.lowercased().contains(q) || $0.turns.contains { $0.u.lowercased().contains(q) } }
        let files = store.computers.flatMap { c in flatten(c.id, store.rootFolders(c.id), []).filter { $0.node.n.lowercased().contains(q) } }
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
    @Environment(Store.self) private var store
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
            Button { store.path.append(.newComputer) } label: {
                Label { VStack(alignment: .leading) { Text("A new cloud computer"); Text("Keeps working when your phone is locked").font(.footnote).foregroundStyle(.secondary) } }
                    icon: { Image(systemName: "cloud") }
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
    @Environment(Store.self) private var store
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
                Button { store.signIn() } label: { Text("Sign In").frame(maxWidth: .infinity) }
                    .buttonStyle(.glassProminent).controlSize(.large)
                    .disabled(store.startError != nil || state == .blocked)
            }
            Text("By continuing you agree to the Terms and Privacy Policy.").font(.footnote).foregroundStyle(.secondary).padding(.top, 6)
        }
        .padding(24)
    }
}
