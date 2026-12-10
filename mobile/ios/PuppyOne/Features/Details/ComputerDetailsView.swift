import SwiftUI

/// Exploring one computer: its files and, on a cloud computer, its screen, as pages you swipe between under a
/// floating glass tab bar whose lens follows your finger. Its settings open from the top right.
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
            .background(Color(.systemGroupedBackground))
            .safeAreaInset(edge: .bottom) {
                if tabs.count > 1 {
                    PageTabs(tabs: tabs, pos: at, title: { $0.title(c) }) { t in withAnimation(.snappy) { tab = t } }
                }
            }
            .sensoryFeedback(.selection, trigger: tab)
            .onChange(of: tab) { _, t in if let t { store.navigator.computerTab[cid] = t } }
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .principal) {
                    VStack(spacing: 1) {
                        HStack(spacing: 6) {
                            ComputerMark(c, size: 18, busy: store.directory.isBusy(cid))
                            Text(c.name).font(.headline).lineLimit(1)
                        }
                        if tabs.count > 1 {
                            Text(sel.title(c)).font(.caption).foregroundStyle(.secondary)
                        }
                    }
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
        List {
            switch t {
            case .files:
                if store.capabilities.remoteFiles {
                    CoreFilesTab(c: c)
                } else {
                    FilesTab(c: c)
                }
            case .screen:
                if near { ScreenTab(c: c) } else { Section { Color.clear.frame(height: 200).listRowBackground(Color.clear) } }
            }
        }
        .listStyle(.insetGrouped)
        .listSectionSpacing(18)
        // Room for the floating tab bar, so the last row can scroll clear of it.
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

/// A computer's settings, opened from the top right of exploring it: its name, look and sleep, its history,
/// restart and delete.
struct ComputerSettingsView: View {
    @Environment(AppStore.self) private var store
    var cid: String
    @State private var renaming = false
    @State private var newName = ""
    @State private var lookPicker = false
    @State private var confirmRestart = false
    @State private var confirmDelete = false

    var body: some View {
        if let c = store.directory.computer(cid) {
            List {
                SettingsTab(c: c, rename: startRename, look: { lookPicker = true },
                            restart: { confirmRestart = true }, delete: { confirmDelete = true })
            }
            .listStyle(.insetGrouped)
            .listSectionSpacing(18)
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .alert("Rename Computer", isPresented: $renaming) {
                TextField("Name", text: $newName)
                Button("Cancel", role: .cancel) {}
                Button("Rename") { store.renameComputer(cid, to: newName) }
            }
            .sheet(isPresented: $lookPicker) { LookPicker(cid: cid).presentationDetents([.medium, .large]) }
            .confirmationDialog("Restart \(c.name)?", isPresented: $confirmRestart, titleVisibility: .visible) {
                Button("Restart") { store.restartComputer(cid) }
            } message: { Text("Agents working on it stop. Files stay.") }
            .confirmationDialog("Delete \(c.name)?", isPresented: $confirmDelete, titleVisibility: .visible) {
                Button(c.isCloud ? "Delete Computer" : "Remove", role: .destructive) { store.deleteComputer(cid) }
            } message: {
                Text(c.isCloud ? "Its files and chats are deleted for good." : "PuppyOne stops showing it here. Nothing on the computer is deleted.")
            }
        } else {
            ContentUnavailableView("Computer removed", systemImage: "desktopcomputer")
        }
    }

    private func startRename() {
        newName = store.directory.computer(cid)?.name ?? ""
        renaming = true
    }
}

/// A computer's history, opened from its Settings. Your own computer's history is what changed in git.
struct ComputerHistoryView: View {
    @Environment(AppStore.self) private var store
    var cid: String

    var body: some View {
        if let c = store.directory.computer(cid) {
            List {
                if store.capabilities.remoteFiles {
                    CoreHistoryTab(c: c)
                } else if c.isCloud {
                    HistoryTab(c: c)
                } else {
                    ChangesTab(c: c)
                }
            }
            .listStyle(.insetGrouped)
            .listSectionSpacing(18)
            .navigationTitle(c.isCloud ? "History" : "Changes")
            .navigationBarTitleDisplayMode(.inline)
        } else {
            ContentUnavailableView("Computer removed", systemImage: "desktopcomputer")
        }
    }
}

/// A computer's pages as a floating glass tab bar; the lens slides with the pager.
struct PageTabs: View {
    var tabs: [ComputerTab]
    var pos: CGFloat
    var title: (ComputerTab) -> String
    var select: (ComputerTab) -> Void
    static let item: CGFloat = 78

    var body: some View {
        ZStack(alignment: .leading) {
            Capsule().fill(Color(.tertiarySystemFill))
                .frame(width: Self.item, height: 54)
                .offset(x: min(max(pos, 0), CGFloat(max(tabs.count - 1, 0))) * Self.item)
            HStack(spacing: 0) {
                ForEach(Array(tabs.enumerated()), id: \.element) { i, t in
                    let on = abs(CGFloat(i) - pos) < 0.5
                    Button { select(t) } label: {
                        VStack(spacing: 3) {
                            Image(systemName: t.symbol).font(.system(size: 18, weight: .medium)).frame(height: 22)
                            Text(title(t)).font(.system(size: 10, weight: .semibold))
                        }
                        .foregroundStyle(on ? Color.accentColor : Color.primary)
                        .frame(width: Self.item, height: 54)
                        .contentShape(Capsule())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(title(t))
                    .accessibilityIdentifier("tab-\(t.rawValue)")
                    .accessibilityAddTraits(on ? .isSelected : [])
                }
            }
        }
        .padding(4)
        .glassEffect(.regular.interactive(), in: .capsule)
        .padding(.bottom, 4)
    }
}
