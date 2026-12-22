import SwiftUI

/// A computer, opened from Home (v7: Codex's structure, PuppyOne's look). The bar: Back with the count
/// of what waits elsewhere, this computer's name in the middle (tap to see the others),
/// its settings. Every tab opens with the same thin strip (what it shows, and one quiet action). At the bottom,
/// the current tool above our tab glyphs. Remote input and the Agent composer never share a field.
struct ComputerPage: View {
    @Environment(AppStore.self) private var store
    let cid: String
    /// The other computers, showing above the page.
    @State private var others = false
    @Environment(\.layoutDirection) private var direction
    @State private var fileRegion = FileSwipeRegion()
    @State private var listOffsets: [ComputerTab: CGPoint] = [:]
    /// A suggestion tapped on an empty computer, for the box.
    @State private var prefill: String?
    @State private var fullScreen = false
    private var space: ComputerWorkspace { store.workspace(cid) }
    private var draft: ComputerDraft { space.chats.draft }
    @FocusState private var boxFocus: Bool

    var body: some View {
        if let c = store.directory.computer(cid) {
            let tabs = ComputerTab.tabs(for: c)
            let tab = current(in: tabs)
            let folder = tab == .files ? store.navigator.filesPath[cid] ?? [] : []
            Group {
                if tab == .screen, store.inputEnabled(cid), let feed = store.screenFeed(cid) {
                    // Keep the page pan and pull-to-refresh out of both remote gesture surfaces.
                    VStack(spacing: 0) {
                        switcher
                        ControlledScreen(c: c, feed: feed) { fullScreen = true }
                    }
                    .padding(.bottom, ComputerTabBar.height + 6)
                } else {
                    browsing(c, tab: tab, folder: folder)
                }
            }
            .navigationBarBackButtonHidden(!folder.isEmpty)
            .gesture(FolderBackSwipe(enabled: !folder.isEmpty, region: fileRegion, direction: direction) {
                up(from: folder)
            })
            .background(PO.canvas)
            .onChange(of: tab) { boxFocus = false }
            .onChange(of: store.inputEnabled(cid)) { _, enabled in
                if enabled { boxFocus = false }
            }
            .sensoryFeedback(.selection, trigger: tab)
            .sensoryFeedback(.impact(weight: .light), trigger: others) { _, now in now }
            .navigationTitle(c.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { toolbar(c, folder: folder) }
            .fullScreenCover(isPresented: $fullScreen) { FullScreenView(cid: cid) }
        } else {
            ContentUnavailableView("Computer removed", systemImage: "desktopcomputer")
        }
    }

    @ViewBuilder private var switcher: some View {
        if others {
            ComputerSwitcher(current: cid) { pick($0) }
                .transition(.move(edge: .top).combined(with: .opacity))
        }
    }

    private func browsing(_ c: Computer, tab: ComputerTab, folder: [String]) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                switcher
                switch tab {
                case .chats:
                    ComputerChatList(c: c, folder: chatFolder(for: c), refreshID: space.chats.refreshID,
                                     pickFolder: { draft.selectFolder($0, on: c) }) {
                        prefill = $0
                    }
                case .files:
                    ComputerFiles(c: c, query: space.files.query, refreshID: space.files.refreshID, region: fileRegion)
                case .screen: ComputerScreen(c: c, draft: draft) {
                    fullScreen = true
                }
                }
            }
            .padding(.bottom, 24)
        }
        .rememberingScroll(listOffsets[tab]) { listOffsets[tab] = $0 }
        .id(tab)
        .onChange(of: store.navigator.filesPath[cid]) { listOffsets[.files] = nil }
        .scrollIndicators(.hidden)
        .scrollBounceBehavior(.always, axes: .vertical)
        .scrollDismissesKeyboard(.interactively)
        .refreshable { store.refresh(tab, on: cid) }
        .overlay(alignment: .bottomTrailing) {
            if tab == .files, store.filesReady(cid), !folder.isEmpty, !boxFocus, space.files.query.isEmpty {
                EditWithAI(cid: cid, path: folder, folder: true)
            }
        }
        .safeAreaInset(edge: .bottom) { box(c, tab).padding(.bottom, 6).computerBarBackground() }
    }

    /// What the box does on each tab.
    @ViewBuilder
    private func box(_ c: Computer, _ tab: ComputerTab) -> some View {
        @Bindable var files = space.files
        switch tab {
        case .chats:
            let folder = chatFolder(for: c)
            if c.canSend(in: folder) {
                ChatStarter(place: Place(cid: c.id, folder: folder), showPlace: false,
                            draft: draft, prefill: $prefill) { id in
                    store.navigator.path.append(.chat(id))
                }
                .id(folder)
            } else {
                Text(c.status == .offline ? "Computer offline" : c.folders.isEmpty ? "No folder allows Agents" : "Choose a folder to start a chat")
                    .font(PO.note).foregroundStyle(PO.muted).frame(minHeight: 50)
            }
        case .files:
            let folder = c.displayPath(store.navigator.filesPath[c.id] ?? []).last ?? c.name
            ComposerBar(text: $files.query, placeholder: String(localized: "Search \(folder)"),
                        typing: $boxFocus, identifier: "files-search", leading: icon("magnifyingglass", label: "Search"),
                        canSend: false, send: {}, sends: false) { EmptyView() }
        case .screen:
            if c.canStartChat {
                ScreenComposer(c: c, draft: draft, focus: $boxFocus)
            }
        }
    }

    private func chatFolder(for c: Computer) -> String? {
        c.validFolder(draft.folder)
    }

    /// The box's plain leading icon; it only puts the cursor in the box.
    private func icon(_ symbol: String, label: LocalizedStringKey) -> some View {
        Button { boxFocus = true } label: {
            Image(systemName: symbol).font(.system(size: 18)).foregroundStyle(PO.ink)
        }
        .accessibilityLabel(label)
    }

    @ToolbarContentBuilder
    private func toolbar(_ c: Computer, folder: [String]) -> some ToolbarContent {
        let waiting = store.asks(otherThan: cid)
        if !folder.isEmpty {
            ToolbarItem(placement: .topBarLeading) {
                Button { up(from: folder) } label: { Image(systemName: "chevron.backward") }
                    .accessibilityLabel("Parent folder")
                    .accessibilityIdentifier("files-up")
            }
        }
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

    /// The tab showing: the one last chosen for this computer, its chats otherwise.
    private func current(in tabs: [ComputerTab]) -> ComputerTab {
        let t = store.navigator.computerTab[cid] ?? .chats
        return tabs.contains(t) ? t : .chats
    }

    /// Whether there is anywhere else to go: another computer, or a new one.
    private var canSwitch: Bool {
        store.directory.computers.count > 1 || store.capabilities.createComputer
    }

    private func pick(_ id: String) {
        withAnimation(.snappy) { others = false }
        if id == ComputerSwitcher.newComputer {
            store.navigator.path.append(.newComputer)
        } else {
            store.navigator.switchComputer(from: cid, to: id)
        }
    }

    private func up(from folder: [String]) {
        boxFocus = false
        withAnimation(.snappy) { store.navigator.upOneFolder(on: cid, from: folder) }
    }
}

/// Read by the recognizer only. Scrolling must not rebuild the entire page on every frame.
@MainActor final class FileSwipeRegion {
    var top: CGFloat = .infinity
}

/// Reject vertical flicks *before* acquiring the drag. Deciding in `onEnded` is too late:
/// the scroll view has already lost its pan, particularly on a fast first movement.
private struct FolderBackSwipe: UIGestureRecognizerRepresentable {
    let enabled: Bool
    let region: FileSwipeRegion
    let direction: LayoutDirection
    let back: @MainActor () -> Void

    func makeCoordinator(converter: CoordinateSpaceConverter) -> Coordinator { Coordinator(self) }

    func makeUIGestureRecognizer(context: Context) -> UIPanGestureRecognizer {
        let pan = UIPanGestureRecognizer()
        pan.maximumNumberOfTouches = 1
        pan.delegate = context.coordinator
        pan.isEnabled = enabled
        return pan
    }

    func updateUIGestureRecognizer(_ pan: UIPanGestureRecognizer, context: Context) {
        context.coordinator.swipe = self
        if pan.isEnabled != enabled { pan.isEnabled = enabled }
    }

    func handleUIGestureRecognizerAction(_ pan: UIPanGestureRecognizer, context: Context) {
        guard pan.state == .ended else { return }
        let delta = pan.translation(in: nil)
        if horizontal(delta) && abs(delta.x) >= 56 { context.coordinator.action?() }
    }

    private func horizontal(_ delta: CGPoint) -> Bool {
        (direction == .rightToLeft ? -delta.x : delta.x) > abs(delta.y) * 1.6
    }

    final class Coordinator: NSObject, UIGestureRecognizerDelegate {
        var swipe: FolderBackSwipe
        var action: (@MainActor () -> Void)?
        init(_ swipe: FolderBackSwipe) { self.swipe = swipe }

        func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                               shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
            guard let scroll = other.view as? UIScrollView else { return false }
            return other === scroll.panGestureRecognizer
        }

        func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
            guard let pan = recognizer as? UIPanGestureRecognizer,
                  swipe.enabled, swipe.horizontal(pan.velocity(in: nil)),
                  pan.location(in: nil).y - pan.translation(in: nil).y >= swipe.region.top else { return false }
            action = swipe.back
            return true
        }
    }
}
