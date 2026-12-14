import SwiftUI

/// A computer's page. Every computer sits in a row in the bar (this one lit); below, this one with its screen
/// and what it's doing, then its chats. Swipe sideways, or tap another in the row, to go to the next computer.
/// Past the last one waits an empty place for a new cloud computer, like the last page of a Home Screen.
/// Typing at the bottom starts a new chat right here, so there is no "where does it run" step.
struct ComputerPage: View {
    /// The pager's id for the empty place after the last computer.
    static let newPage = "+new"
    @Environment(AppStore.self) private var store
    @Environment(\.zoomSpace) private var zoom
    let cid: String
    @State private var current: String?
    /// Where the pager is, in pages, as it moves (the wheel in the bar follows it).
    @State private var pos: CGFloat?

    init(cid: String) {
        self.cid = cid
        _current = State(initialValue: cid)
    }

    var body: some View {
        let sel = current ?? cid
        let here = store.directory.computer(sel)
        let canAdd = store.capabilities.createComputer
        ScrollViewReader { proxy in
            ScrollView(.horizontal) {
                LazyHStack(spacing: 0) {
                    ForEach(store.directory.computers) { c in
                        ComputerChats(c: c)
                            .containerRelativeFrame(.horizontal)
                            .id(c.id)
                    }
                    if canAdd {
                        NewComputerPage { id in await turn(to: id) }
                            .containerRelativeFrame(.horizontal)
                            .id(Self.newPage)
                    }
                }
                .scrollTargetLayout()
            }
            .scrollTargetBehavior(.paging)
            .scrollPosition(id: $current)
            .onScrollGeometryChange(for: CGFloat.self) { g in
                g.containerSize.width > 0 ? g.contentOffset.x / g.containerSize.width : 0
            } action: { _, v in pos = v }
            .task {
                // Opened from a tile on Home, the pager sometimes stays on the first page although `current` (and
                // so the title) is the computer you tapped. Put it on that computer, without a slide.
                await Task.yield()
                let id = current ?? cid
                if abs((pos ?? 0) - index(of: id)) > 0.01 {
                    var jump = Transaction()
                    jump.disablesAnimations = true
                    withTransaction(jump) { proxy.scrollTo(id) }
                }
            }
        }
        .sensoryFeedback(.selection, trigger: current)
        .scrollIndicators(.hidden)
        .background(PO.canvas)
        .safeAreaInset(edge: .bottom) {
            if let here {
                ChatStarter(place: Place(cid: here.id, folder: here.folders.first), showPlace: false) { id in
                    store.navigator.path.append(.chat(id))
                }
            }
        }
        .navigationTitle(here?.name ?? (sel == Self.newPage ? String(localized: "New Cloud Computer") : ""))
        .navigationBarTitleDisplayMode(.inline)
        // Sideways swipes belong to the pager; Home is only ever this button.
        .navigationBarBackButtonHidden(true)
        .noSwipeBack()
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                Button { store.navigator.path.removeAll() } label: { Image(systemName: "chevron.backward") }
                    .accessibilityLabel("Computers")
                    .accessibilityIdentifier("home")
            }
            ToolbarItem(placement: .principal) {
                ComputersCarousel(pos: pos ?? index(of: sel), current: sel, showsNew: canAdd) { id in
                    withAnimation(.snappy) { current = id }
                }
            }
        }
        .zoomFrom(sel, in: zoom)
        .overlay {
            if here == nil && sel != Self.newPage { ContentUnavailableView("Computer removed", systemImage: "desktopcomputer") }
        }
    }

    /// A new computer was just made on the last page: turn to it once it is in the row.
    private func turn(to id: String) async {
        for _ in 0..<40 where store.directory.computer(id) == nil {
            try? await Task.sleep(for: .milliseconds(100))
        }
        withAnimation(.snappy) { current = id }
    }

    private func index(of id: String) -> CGFloat {
        let list = store.directory.computers
        return CGFloat(id == Self.newPage ? list.count : list.firstIndex { $0.id == id } ?? 0)
    }
}

/// One computer's page in the pager: the computer, its name and what it's doing, one Explore button beside
/// them (its files, screen and settings are all in there), then its chats.
private struct ComputerChats: View {
    @Environment(AppStore.self) private var store
    var c: Computer

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("ComputerChats")
        #endif
        let chats = store.directory.chats(on: c.id)
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                header
                if chats.isEmpty {
                    VStack(spacing: 2) {
                        Text("No chats on \(c.name) yet").foregroundStyle(PO.ink)
                        Text("Type below to start one.").foregroundStyle(PO.subtle)
                    }
                    .font(PO.text)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: .infinity)
                    .padding(.horizontal, 32).padding(.top, 64)
                } else {
                    // Flat, as desktop's sidebar lists chats: no card, no lines between them.
                    LazyVStack(spacing: 0) {
                        ForEach(chats, id: \.id) { ch in
                            NavigationLink(value: Route.chat(ch.id)) {
                                ComputerChatRow(chat: ch, dim: c.status == .offline)
                            }
                            .buttonStyle(FlatRowStyle())
                            .accessibilityIdentifier("chat-\(ch.id)")
                            .contextMenu {
                                if store.capabilities.chatEdits {
                                    Button(role: .destructive) { store.deleteChat(ch.id) } label: { Label("Delete", systemImage: "trash") }
                                }
                            }
                        }
                    }
                    .padding(.top, 20)
                }
            }
            .padding(.bottom, 24)
        }
        .scrollIndicators(.hidden)
        .refreshable { store.reload() }
    }

    private var header: some View {
        HStack(spacing: 14) {
            Button(action: explore) { BigComputer(c, size: 56) }
                .buttonStyle(.plain)
                .accessibilityLabel("Explore \(c.name)")
            VStack(alignment: .leading, spacing: 1) {
                Text(c.name).font(PO.title).foregroundStyle(PO.ink).lineLimit(1).minimumScaleFactor(0.8)
                // Only when something is going on; an idle computer is just its name.
                if let p = store.directory.presence[c.id], !p.text.isEmpty {
                    PresenceLine(p: p).font(PO.text)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Button("Explore", action: explore)
                .buttonStyle(QuietButtonStyle(height: 34))
                .fixedSize()
                .accessibilityIdentifier("explore")
        }
        .padding(.horizontal, 20).padding(.top, 14)
    }

    /// Into the computer: its files first (or the page you were on last time).
    private func explore() {
        store.navigator.path.append(.computerDetails(c.id))
    }
}

/// A chat on a computer's page, on one line: who works on it, its title, and on the right when it last
/// moved (or a ring while it works, an amber dot when it waits for you).
private struct ComputerChatRow: View {
    var chat: ChatModel
    var dim = false

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("ComputerChatRow#\(chat.id)")
        #endif
        HStack(spacing: 14) {
            AgentMark(kind: chat.agent, size: 20).opacity(dim ? 0.5 : 1)
            Text(chat.t).foregroundStyle(dim ? PO.muted : PO.ink).lineLimit(1)
            Spacer(minLength: 8)
            switch chat.st {
            case .working: Ring().frame(width: 16)
            case .approval: WaitingDot().frame(width: 16)
            case .queued: Text("Waiting").foregroundStyle(PO.subtle)
            default: Text(chat.tm).foregroundStyle(PO.subtle).monospacedDigit()
            }
        }
        .font(PO.text)
        .padding(.horizontal, 12)
        .frame(height: 48)
        .contentShape(Rectangle())
    }
}
