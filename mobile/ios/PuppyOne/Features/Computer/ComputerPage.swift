import SwiftUI

/// A computer, opened from Home. At the top the computer and what it is doing; below, one of its views — its
/// chats, its files or (a cloud computer's) screen — chosen by the tabs at the bottom, with the composer just above
/// them, so a new chat starts right here. Back, or a swipe in from the left edge, goes Home; beside Back, how many
/// chats wait on the other computers. The other computers stay out of the way: pull the page down, or tap the ⌄
/// beside the name, and they show above it.
struct ComputerPage: View {
    @Environment(AppStore.self) private var store
    let cid: String
    /// The other computers, showing above the page.
    @State private var others = false
    /// A pull that showed them must let the page settle before another can.
    @State private var pullArmed = true
    /// The name went up under the bar, so the bar says it.
    @State private var pastHeader = false
    @State private var typing = false

    /// Where the page is scrolled, kept to what the page reacts to so scrolling doesn't redraw it.
    private struct Scroll: Equatable {
        var pastHeader = false
        var pulled = false
        var settled = true
    }

    var body: some View {
        if let c = store.directory.computer(cid) {
            let tabs = ComputerTab.tabs(for: c)
            let tab = current(in: tabs)
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    if others {
                        ComputerSwitcher(current: cid) { pick($0) }
                            .transition(.move(edge: .top).combined(with: .opacity))
                    }
                    ComputerHeader(c: c, othersShown: others, canSwitch: canSwitch,
                                   toggleOthers: { withAnimation(.snappy) { others.toggle() } },
                                   openFace: { select(c.isCloud ? .screen : .files) })
                    switch tab {
                    case .chats: ComputerChatList(c: c)
                    case .files: ComputerFiles(c: c)
                    case .screen: ComputerScreen(c: c)
                    }
                }
                .padding(.bottom, 24)
            }
            // Each tab scrolls on its own.
            .id(tab)
            .scrollIndicators(.hidden)
            .scrollBounceBehavior(.always, axes: .vertical)
            .onScrollGeometryChange(for: Scroll.self) { g in
                let y = g.contentOffset.y + g.contentInsets.top
                return Scroll(pastHeader: y > 64, pulled: y < -72, settled: y > -6)
            } action: { _, s in scrolled(s) }
            .background(PO.canvas)
            .safeAreaInset(edge: .bottom) { bottom(c, tabs: tabs, tab: tab) }
            .sensoryFeedback(.selection, trigger: tab)
            .sensoryFeedback(.impact(weight: .light), trigger: others) { _, now in now }
            .navigationTitle(c.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { toolbar(c) }
        } else {
            ContentUnavailableView("Computer removed", systemImage: "desktopcomputer")
        }
    }

    /// The composer, and under it the tabs (out of the keyboard's way while typing).
    private func bottom(_ c: Computer, tabs: [ComputerTab], tab: ComputerTab) -> some View {
        VStack(spacing: 6) {
            ChatStarter(place: Place(cid: c.id, folder: c.folders.first), showPlace: false, editing: $typing) { id in
                store.navigator.path.append(.chat(id))
            }
            if !typing && tabs.count > 1 {
                ComputerTabBar(tabs: tabs, selection: tab) { select($0) }
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .animation(.snappy, value: typing)
    }

    @ToolbarContentBuilder
    private func toolbar(_ c: Computer) -> some ToolbarContent {
        let waiting = store.asks(otherThan: cid)
        // Beside the stack's own Back (which keeps the system swipe-back): what waits on the other computers.
        if waiting > 0 {
            ToolbarItem(placement: .topBarLeading) {
                Button { store.navigator.path.removeAll() } label: { AsksBadge(count: waiting) }
                    .accessibilityLabel(waiting == 1 ? String(localized: "1 chat needs you on another computer")
                                                     : String(localized: "\(waiting) chats need you on other computers"))
                    .accessibilityHint("Goes to all your computers")
                    .accessibilityIdentifier("asks-elsewhere")
            }
        }
        ToolbarItem(placement: .principal) {
            Text(c.name).font(.system(size: 16, weight: .semibold)).foregroundStyle(PO.ink).lineLimit(1)
                .opacity(pastHeader ? 1 : 0)
                .animation(.easeOut(duration: 0.15), value: pastHeader)
                .accessibilityHidden(!pastHeader)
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
        others = false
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

    /// The bar takes the name once the header has gone up; pulling down past the top shows the other computers.
    private func scrolled(_ s: Scroll) {
        pastHeader = s.pastHeader
        if s.pulled && pullArmed && canSwitch && !others {
            pullArmed = false
            withAnimation(.snappy) { others = true }
        }
        if s.settled { pullArmed = true }
    }
}
