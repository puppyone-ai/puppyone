import SwiftUI

/// A computer, opened from Home (v7: Codex's structure, PuppyOne's look). The bar: Back with the count
/// of what waits elsewhere, this computer's name in the middle (tap to see the others),
/// its settings. Every tab opens with the same thin strip (what it shows, and one quiet action). At the bottom,
/// one box doing what the tab is for (with the Agent's mark on Chats and Screen) above our minimal tab glyphs.
struct ComputerPage: View {
    @Environment(AppStore.self) private var store
    let cid: String
    /// The other computers, showing above the page.
    @State private var others = false
    @Environment(\.layoutDirection) private var direction
    @State private var fileRegion = FileSwipeRegion()
    @State private var refreshID = 0
    @State private var typing = false
    /// A suggestion tapped on an empty computer, for the box.
    @State private var prefill: String?
    @State private var fullScreen = false
    @State private var openKeyboard = false
    private var draft: ComputerDraft { store.navigator.draft(for: cid) }
    @FocusState private var boxFocus: Bool

    var body: some View {
        if let c = store.directory.computer(cid) {
            let tabs = ComputerTab.tabs(for: c)
            let tab = current(in: tabs)
            let folder = tab == .files ? store.navigator.filesPath[cid] ?? [] : []
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    if others {
                        ComputerSwitcher(current: cid) { pick($0) }
                            .transition(.move(edge: .top).combined(with: .opacity))
                    }
                    switch tab {
                    case .chats:
                        ComputerChatList(c: c, folder: chatFolder(for: c), refreshID: refreshID, pickFolder: { store.navigator.chatFolder[c.id] = $0 }) {
                            prefill = $0
                        }
                    case .files:
                        ComputerFiles(c: c, query: draft.files, refreshID: refreshID, region: fileRegion)
                    case .screen: ComputerScreen(c: c, draft: draft) {
                        openKeyboard = false
                        fullScreen = true
                    }
                    }
                }
                .padding(.bottom, 24)
            }
            // Each tab scrolls on its own.
            .id(tab)
            .scrollIndicators(.hidden)
            .scrollBounceBehavior(.always, axes: .vertical)
            .scrollDismissesKeyboard(.interactively)
            .refreshable { await refresh(tab) }
            .navigationBarBackButtonHidden(!folder.isEmpty)
            .gesture(FolderBackSwipe(enabled: !folder.isEmpty, region: fileRegion, direction: direction) {
                up(from: folder)
            })
            .background(PO.canvas)
            .safeAreaInset(edge: .bottom) { bottom(c, tabs: tabs, tab: tab) }
            .sensoryFeedback(.selection, trigger: tab)
            .sensoryFeedback(.impact(weight: .light), trigger: others) { _, now in now }
            .navigationTitle(c.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { toolbar(c, folder: folder) }
            .fullScreenCover(isPresented: $fullScreen) { FullScreenView(cid: cid, keyboard: openKeyboard) }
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
        .frame(maxWidth: .infinity)
        // Only the lip fades. Nothing behind the box, tabs or home indicator shows through.
        .background(PO.canvas, ignoresSafeAreaEdges: [.horizontal, .bottom])
        .background(alignment: .top) {
            LinearGradient(colors: [PO.canvas.opacity(0), PO.canvas], startPoint: .top, endPoint: .bottom)
                .frame(height: 20)
                .offset(y: -20)
                .allowsHitTesting(false)
        }
        .animation(.snappy, value: editing)
    }

    /// What the box does on each tab.
    @ViewBuilder
    private func box(_ c: Computer, _ tab: ComputerTab) -> some View {
        @Bindable var draft = draft
        switch tab {
        case .chats:
            let folder = chatFolder(for: c)
            if c.canSend(in: folder) {
                ChatStarter(place: Place(cid: c.id, folder: folder), showPlace: false, agentRefreshID: refreshID,
                            editing: $typing, prefill: $prefill, saved: $draft.chat) { id in
                    store.navigator.path.append(.chat(id))
                }
                .id(folder)
            } else {
                Text(c.status == .offline ? "Computer offline" : c.folders.isEmpty ? "No folder allows Agents" : "Choose a folder to start a chat")
                    .font(PO.note).foregroundStyle(PO.muted).frame(minHeight: 50)
            }
        case .files:
            let folder = c.displayPath(store.navigator.filesPath[c.id] ?? []).last ?? c.name
            ComposerBar(text: $draft.files, placeholder: String(localized: "Search \(folder)"),
                        typing: $boxFocus, identifier: "files-search", leading: icon("magnifyingglass", label: "Search"),
                        canSend: false, send: {}, sends: false) { EmptyView() }
        case .screen:
            if c.canStartChat {
                ScreenComposer(c: c, draft: draft, focus: $boxFocus) {
                    openKeyboard = true
                    fullScreen = true
                }
            } else if store.inputEnabled(c.id) {
                Button("Keyboard") {
                    openKeyboard = true
                    fullScreen = true
                }.buttonStyle(QuietButtonStyle())
            }
        }
    }

    private func chatFolder(for c: Computer) -> String? {
        c.validFolder(store.navigator.chatFolder[c.id])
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

    private func select(_ t: ComputerTab) {
        boxFocus = false
        if t != .screen { store.navigator.tookOver.remove(cid) }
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

    private func up(from folder: [String]) {
        boxFocus = false
        withAnimation(.snappy) { store.navigator.upOneFolder(on: cid, from: folder) }
    }

    private func refresh(_ tab: ComputerTab) async {
        guard !Task.isCancelled, store.signedIn, !store.signingOut,
              store.navigator.path.last == .computer(cid) else { return }
        store.reload()
        refreshID &+= 1
        if tab == .files, case .failed = store.filesState[cid] {
            store.openFiles(cid, again: true)
        }
        if tab == .screen, let feed = store.screenFeed(cid) {
            switch feed.state {
            case .failed, .off, .unavailable, .noDesktop: feed.retry(wake: false)
            default: break
            }
        }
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
