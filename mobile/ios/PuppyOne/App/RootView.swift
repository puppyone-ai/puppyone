import SwiftUI

/// The app's root: sign-in, or the stack that starts at your computers.
struct RootView: View {
    @Environment(AppStore.self) var store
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
        .preferredColorScheme(
            store.preferences.appearance == .system ? nil : store.preferences.appearance == .dark ? .dark : .light
        )
    }

    private var mainStack: some View {
        @Bindable var navigator = store.navigator
        return NavigationStack(path: $navigator.path) {
            HomeView()
                .navigationDestination(for: Route.self) { route in
                    switch route {
                    case .chat(let id): ChatView(id: id)
                    case .computer(let cid): ComputerPage(cid: cid)
                    case .computerDetails(let cid): ComputerView(cid: cid, start: store.navigator.computerTab[cid] ?? .files)
                    case .computerSettings(let cid): ComputerSettingsView(cid: cid)
                    case .history(let cid): ComputerHistoryView(cid: cid)
                    case .folder(let cid, let path):
                        if store.capabilities.remoteFiles {
                            CoreFolderView(cid: cid, path: path)
                        } else {
                            FolderView(cid: cid, path: path)
                        }
                    case .file(let cid, let path):
                        if store.capabilities.remoteFiles {
                            CoreFileView(cid: cid, path: path)
                        } else {
                            FileView(cid: cid, path: path)
                        }
                    case .commit(let cid, let id):
                        if store.capabilities.remoteFiles {
                            CoreVersionView(cid: cid, id: id)
                        } else {
                            CommitView(cid: cid, id: id)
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
        .sheet(isPresented: $navigator.showNewChat) { NewChatSheet() }
        .overlay(alignment: .top) { IslandScreen() }
        .statusBarHidden(store.islandChat != nil && store.navigator.islandExpanded)
    }
}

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
