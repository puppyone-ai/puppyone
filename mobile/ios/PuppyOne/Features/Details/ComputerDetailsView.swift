import SwiftUI

/// Exploring one computer: its files and, on a cloud computer, its screen, as pages you swipe between under a
/// floating glass switch. The computer is in the middle of the bar; its settings open from the gear on the right.
/// The pages are PuppyOne's own (flat rows on the paper canvas); glass is only on the bar's buttons and the switch.
struct ComputerView: View {
    @Environment(AppStore.self) private var store
    var cid: String
    @State private var tab: ComputerTab?
    /// Where the pager is, in pages, as it moves.
    @State private var pos: CGFloat?

    init(cid: String, start: ComputerTab = .files) {
        self.cid = cid
        _tab = State(initialValue: start)
    }

    var body: some View {
        if let c = store.directory.computer(cid) {
            let tabs = ComputerTab.tabs(for: c)
            let sel = tab.flatMap { tabs.contains($0) ? $0 : nil } ?? .files
            let at = pos ?? CGFloat(tabs.firstIndex(of: sel) ?? 0)
            ScrollView(.horizontal) {
                LazyHStack(spacing: 0) {
                    ForEach(Array(tabs.enumerated()), id: \.element) { i, t in
                        page(t, c, near: abs(CGFloat(i) - at) < 1, tabBar: tabs.count > 1)
                            .containerRelativeFrame(.horizontal)
                            .id(t)
                    }
                }
                .scrollTargetLayout()
            }
            .scrollTargetBehavior(.paging)
            .scrollPosition(id: $tab)
            .onScrollGeometryChange(for: CGFloat.self) { g in
                g.containerSize.width > 0 ? g.contentOffset.x / g.containerSize.width : 0
            } action: { _, v in pos = v }
            .scrollIndicators(.hidden)
            .scrollDisabled(tabs.count < 2)
            .background(PO.canvas)
            .safeAreaInset(edge: .bottom) {
                if tabs.count > 1 {
                    PageTabs(tabs: tabs, pos: at, title: { $0.title(c) }) { t in withAnimation(.snappy) { tab = t } }
                }
            }
            .sensoryFeedback(.selection, trigger: tab)
            .onChange(of: tab) { _, t in if let t { store.navigator.computerTab[cid] = t } }
            .navigationTitle(c.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .principal) {
                    HStack(spacing: 8) {
                        BigComputer(c, size: 22, face: .plain, badge: false)
                        Text(c.name).font(.system(size: 16, weight: .semibold)).foregroundStyle(PO.ink).lineLimit(1)
                    }
                    .accessibilityElement(children: .combine)
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button { store.navigator.path.append(.computerSettings(cid)) } label: {
                        Image(systemName: "gearshape")
                    }
                    .accessibilityLabel("Settings")
                    .accessibilityIdentifier("computer-settings")
                }
            }
        } else {
            ContentUnavailableView("Computer removed", systemImage: "desktopcomputer")
        }
    }

    /// One page. The screen only opens its stream while its page is (partly) on screen.
    @ViewBuilder
    private func page(_ t: ComputerTab, _ c: Computer, near: Bool, tabBar: Bool) -> some View {
        Group {
            switch t {
            case .files: ExploreFiles(c: c)
            case .screen: ExploreScreen(c: c, near: near)
            }
        }
        // Room for the floating switch, so the last row can scroll clear of it.
        .contentMargins(.bottom, tabBar ? 76 : 0, for: .scrollContent)
    }
}

extension ComputerTab {
    var symbol: String {
        switch self {
        case .files: "folder"
        case .screen: "display"
        }
    }
    func title(_ c: Computer) -> String {
        switch self {
        case .files: String(localized: "Files")
        case .screen: String(localized: "Screen")
        }
    }
    /// Phones see cloud computers' screens only, so your own computer is just its files.
    static func tabs(for c: Computer) -> [ComputerTab] { c.isCloud ? allCases : [.files] }
}

/// A computer's history, opened from its Settings. Your own computer's history is what changed in git.
struct ComputerHistoryView: View {
    @Environment(AppStore.self) private var store
    var cid: String

    var body: some View {
        if let c = store.directory.computer(cid) {
            Group {
                if store.capabilities.remoteFiles {
                    CoreHistoryTab(c: c)
                } else if c.isCloud {
                    HistoryTab(c: c)
                } else {
                    List { ChangesTab(c: c) }.listStyle(.insetGrouped).scrollContentBackground(.hidden)
                }
            }
            .background(PO.canvas)
            .navigationTitle(c.isCloud ? "History" : "Changes")
            .navigationBarTitleDisplayMode(.inline)
        } else {
            ContentUnavailableView("Computer removed", systemImage: "desktopcomputer")
        }
    }
}

/// A computer's pages as a floating glass switch: icon and name side by side, the one you're on in a light
/// fill that slides with the pager.
struct PageTabs: View {
    var tabs: [ComputerTab]
    var pos: CGFloat
    var title: (ComputerTab) -> String
    var select: (ComputerTab) -> Void
    static let item: CGFloat = 112

    var body: some View {
        ZStack(alignment: .leading) {
            Capsule().fill(PO.control)
                .frame(width: Self.item, height: 40)
                .offset(x: min(max(pos, 0), CGFloat(max(tabs.count - 1, 0))) * Self.item)
            HStack(spacing: 0) {
                ForEach(Array(tabs.enumerated()), id: \.element) { i, t in
                    let on = abs(CGFloat(i) - pos) < 0.5
                    Button { select(t) } label: {
                        HStack(spacing: 7) {
                            Image(systemName: t.symbol).font(.system(size: 16, weight: .medium))
                            Text(title(t))
                        }
                        .font(PO.label)
                        .foregroundStyle(on ? PO.ink : PO.muted)
                        .frame(width: Self.item, height: 40)
                        .contentShape(Capsule())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(title(t))
                    .accessibilityIdentifier("tab-\(t.rawValue)")
                    .accessibilityAddTraits(on ? .isSelected : [])
                }
            }
        }
        .padding(5)
        .glassEffect(.regular.interactive(), in: .capsule)
        .padding(.bottom, 4)
    }
}
