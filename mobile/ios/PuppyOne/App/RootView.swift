import SwiftUI

/// The app's root: sign-in, or the stack that starts at your computers.
struct RootView: View {
    @Environment(AppStore.self) var store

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

    private var pages: some View {
        @Bindable var navigator = store.navigator
        return NavigationStack(path: $navigator.path) {
            HomeView()
                .navigationDestination(for: Route.self) { route in
                    destination(route).safeAreaPadding(.bottom, detailInset(route))
                }
        }
    }

    // Chats and the computer page reserve the dock inside their composer's
    // own inset so the keyboard cannot absorb the space under a text field.
    private func detailInset(_ route: Route) -> CGFloat {
        switch route {
        case .chat, .computer: 0
        default: dockHeight
        }
    }

    @ViewBuilder private func destination(_ route: Route) -> some View {
        switch route {
        case .chat(let id): ChatView(id: id)
        case .computer(let cid): ComputerPage(cid: cid)
        case .computerSettings(let cid): ComputerSettingsView(cid: cid)
        case .history(let cid): ComputerHistoryView(cid: cid)
        case .folder(let cid, let path): FolderPage(cid: cid, path: path)
        case .file(let cid, let path):
            if store.capabilities.remoteFiles {
                CoreFileView(cid: cid, path: path).id(ObjectIdentifier(store.workspace(cid).files.cache))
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

    @State private var dockHeight = ComputerTabBar.height

    private var mainStack: some View {
        @Bindable var navigator = store.navigator
        // Reserve the dock for controls while letting scroll content pass behind its material.
        return pages
        // Resuming another tab is not a push through its parent list. The dock animates independently.
        .transaction(value: navigator.tabRevision) { $0.disablesAnimations = true }
        .overlay(alignment: .bottom) {
            ComputerDock()
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { dockHeight = $0 }
        }
        .onChange(of: navigator.path) { store.rememberPlace() }
        #if DEBUG
        .task { await openFromLaunchArguments() }
        #endif
        .sheet(isPresented: $navigator.showNewChat) { NewChatSheet() }
        .overlay(alignment: .top) { IslandScreen() }
        .statusBarHidden(store.islandChat != nil && store.navigator.islandExpanded)
    }
}
