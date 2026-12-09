import SwiftUI
import WebKit

/// What's on one computer, as pages you swipe between: Files, Screen (cloud computers), History and Settings.
/// A floating glass tab bar at the bottom names them; its lens follows your finger.
struct ComputerView: View {
    @Environment(AppStore.self) private var store
    var cid: String
    @State private var tab: ComputerTab?
    /// Where the pager is, in pages, as it moves.
    @State private var pos: CGFloat?
    @State private var renaming = false
    @State private var newName = ""
    @State private var lookPicker = false
    @State private var confirmRestart = false
    @State private var confirmDelete = false

    init(cid: String, start: ComputerTab = .files) {
        self.cid = cid
        _tab = State(initialValue: start)
    }

    var body: some View {
        if let c = store.computer(cid) {
            let tabs = ComputerTab.tabs(for: c)
            let sel = tab.flatMap { tabs.contains($0) ? $0 : nil } ?? .files
            let at = pos ?? CGFloat(tabs.firstIndex(of: sel) ?? 0)
            ScrollView(.horizontal) {
                LazyHStack(spacing: 0) {
                    ForEach(Array(tabs.enumerated()), id: \.element) { i, t in
                        page(t, c, near: abs(CGFloat(i) - at) < 1)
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
            .background(Color(.systemGroupedBackground))
            .safeAreaInset(edge: .bottom) {
                PageTabs(tabs: tabs, pos: at, title: { $0.title(c) }) { t in withAnimation(.snappy) { tab = t } }
            }
            .sensoryFeedback(.selection, trigger: tab)
            .onChange(of: tab) { _, t in if let t { store.computerTab[cid] = t } }
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .principal) {
                    VStack(spacing: 1) {
                        HStack(spacing: 6) { ComputerMark(c, size: 18, busy: store.isBusy(cid)); Text(c.name).font(.headline).lineLimit(1) }
                        Text(sel.title(c)).font(.caption).foregroundStyle(.secondary)
                    }
                }
            }
            .alert("Rename Computer", isPresented: $renaming) {
                TextField("Name", text: $newName)
                Button("Cancel", role: .cancel) {}
                Button("Rename") { store.backend.renameComputer(computerId: cid, to: newName) }
            }
            .sheet(isPresented: $lookPicker) { LookPicker(cid: cid).presentationDetents([.medium, .large]) }
            .confirmationDialog("Restart \(c.name)?", isPresented: $confirmRestart, titleVisibility: .visible) {
                Button("Restart") { store.backend.restart(computerId: cid) }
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

    /// One page. The screen only opens its stream while its page is (partly) on screen.
    @ViewBuilder
    private func page(_ t: ComputerTab, _ c: Computer, near: Bool) -> some View {
        List {
            switch t {
            case .files:
                switch store.backend.filesPresentation {
                case .local: FilesTab(c: c)
                case .remote: CoreFilesTab(c: c)
                }
            case .screen:
                if near { ScreenTab(c: c) } else { Section { Color.clear.frame(height: 200).listRowBackground(Color.clear) } }
            case .history:
                switch store.backend.filesPresentation {
                case .remote: CoreHistoryTab(c: c)
                case .local: if c.isCloud { HistoryTab(c: c) } else { ChangesTab(c: c) }
                }
            case .settings: SettingsTab(c: c, rename: startRename, look: { lookPicker = true },
                                        restart: { confirmRestart = true }, delete: { confirmDelete = true })
            }
        }
        .listStyle(.insetGrouped)
        .listSectionSpacing(18)
    }

    private func startRename() { newName = store.computer(cid)?.name ?? ""; renaming = true }
}

extension ComputerTab {
    var symbol: String {
        switch self {
        case .files: "folder"
        case .screen: "display"
        case .history: "clock.arrow.circlepath"
        case .settings: "gearshape"
        }
    }
    /// Your own computer's history is what changed in git ("Changes").
    func title(_ c: Computer) -> String {
        switch self {
        case .files: String(localized: "Files")
        case .screen: String(localized: "Screen")
        case .history: c.isCloud ? String(localized: "History") : String(localized: "Changes")
        case .settings: String(localized: "Settings")
        }
    }
    /// Phones see cloud computers' screens only.
    static func tabs(for c: Computer) -> [ComputerTab] { c.isCloud ? allCases : [.files, .history, .settings] }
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
                    .accessibilityAddTraits(on ? .isSelected : [])
                }
            }
        }
        .padding(4)
        .glassEffect(.regular.interactive(), in: .capsule)
        .padding(.bottom, 4)
    }
}

// MARK: files

private struct FilesTab: View {
    @Environment(AppStore.self) private var store
    var c: Computer
    @State private var opened: Set<String> = []
    @State private var closed: Set<String> = []

    var body: some View {
        if c.status == .offline {
            Section { ContentUnavailableView("\(c.name) is offline", systemImage: "wifi.slash", description: Text("Files show again when it’s back. Last seen \(c.seen ?? "a while ago").")) }
        } else if c.status == .creating {
            Section { ProgressView(value: store.backend.createProgress(computerId: c.id) ?? 0) { Text("Setting up \(c.name)…") } }
        } else {
            Section {
                let roots = store.backend.rootFolders(computerId: c.id)
                ForEach(roots) { top in
                    let isOpen = opened.contains(top.n) || (top.n == roots.first?.n && !closed.contains(top.n))
                    Button {
                        withAnimation {
                            if isOpen { opened.remove(top.n); closed.insert(top.n) } else { opened.insert(top.n); closed.remove(top.n) }
                        }
                    } label: {
                        HStack(spacing: 12) {
                            Image(systemName: "folder.fill").font(.system(size: 20)).foregroundStyle(Color.accentColor).frame(width: 26)
                            Text(top.n).foregroundStyle(.primary)
                            Spacer()
                            Text(top.itemCount).foregroundStyle(.secondary)
                            Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(.tertiary)
                                .rotationEffect(.degrees(isOpen ? 90 : 0))
                        }
                    }
                    if isOpen {
                        ForEach(top.kids ?? []) { n in
                            NavigationLink(value: n.isFolder ? Route.folder(c.id, [top.n, n.n]) : Route.file(c.id, [top.n, n.n])) {
                                FileRow(node: n)
                            }
                            .padding(.leading, 36)
                        }
                    }
                }
            }
        }
    }
}

struct FileRow: View {
    var node: FileNode
    var body: some View {
        HStack(spacing: 12) {
            FileIcon(node: node)
            Text(node.n).lineLimit(1)
            Spacer(minLength: 8)
            Text(node.isFolder ? node.itemCount : node.sz ?? "").foregroundStyle(.secondary)
        }
    }
}

/// A folder anywhere below a computer's top folders.
struct FolderView: View {
    @Environment(AppStore.self) private var store
    var cid: String
    var path: [String]

    var body: some View {
        let n = store.backend.fileNode(computerId: cid, path: path)
        List {
            if let kids = n?.kids, !kids.isEmpty {
                ForEach(kids) { k in
                    NavigationLink(value: k.isFolder ? Route.folder(cid, path + [k.n]) : Route.file(cid, path + [k.n])) { FileRow(node: k) }
                }
            } else {
                ContentUnavailableView("Empty folder", systemImage: "folder")
            }
        }
        .navigationTitle(path.last ?? "")
        .navigationSubtitle(store.computer(cid)?.name ?? "")
        .toolbar {
            if store.capabilities.terminal {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { store.path.append(.terminal(cid, path.joined(separator: "/"))) } label: { Image(systemName: "apple.terminal") }
                }
            }
            ToolbarItem(placement: .bottomBar) {
                Button { store.startNewChat(cid, folder: path.joined(separator: "/")) } label: {
                    Label("New Chat Here", systemImage: "square.and.pencil").labelStyle(.titleAndIcon)
                }
            }
        }
    }
}

/// A file: web pages render, Markdown reads, code shows its lines.
struct FileView: View {
    @Environment(AppStore.self) private var store
    var cid: String
    var path: [String]

    var body: some View {
        let node = store.backend.fileNode(computerId: cid, path: path)
        let body = store.backend.fileBody(computerId: cid, path: path)
        Group {
            switch body?.kind {
            case "html": WebPage(html: FitnessPage.html).ignoresSafeArea(edges: .bottom)
            case "md":
                ScrollView { BlocksView(blocks: body?.blocks ?? []).frame(maxWidth: .infinity, alignment: .leading).padding(20) }
            case "code":
                ScrollView([.vertical, .horizontal]) {
                    VStack(alignment: .leading, spacing: 3) {
                        ForEach(Array((body?.lines ?? []).enumerated()), id: \.offset) { i, l in
                            HStack(alignment: .firstTextBaseline, spacing: 14) {
                                Text("\(i + 1)").foregroundStyle(.tertiary).frame(width: 22, alignment: .trailing)
                                Text(l.isEmpty ? " " : l).textSelection(.enabled)
                            }
                        }
                    }
                    .font(.system(.footnote, design: .monospaced))
                    .padding(16)
                }
            default:
                ContentUnavailableView {
                    Label(node?.n ?? "File", systemImage: node.map(fileSymbol) ?? "doc")
                } description: {
                    Text("\(node?.sz ?? "") · Edited \(node?.d ?? "")\nNo preview on the phone. Ask an Agent about it.")
                } actions: {
                    Button("Ask About This File") { askAbout(node) }.buttonStyle(.glassProminent)
                }
            }
        }
        .navigationTitle(path.last ?? "")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Button { askAbout(node) } label: { Label("Ask About This File", systemImage: "bubble.left") }
                    ShareLink(item: (body?.lines ?? body?.blocks?.map(\.text) ?? [path.joined(separator: "/")]).joined(separator: "\n")) {
                        Label("Share", systemImage: "square.and.arrow.up")
                    }
                    Button { store.path.append(.folder(cid, Array(path.dropLast()))) } label: { Label("Show in Folder", systemImage: "folder") }
                        .disabled(path.count < 2)
                } label: { Image(systemName: "ellipsis") }
            }
        }
    }

    private func askAbout(_ node: FileNode?) {
        store.startNewChat(cid, folder: path.dropLast().joined(separator: "/"), text: "看一下 \(node?.n ?? "")：")
    }
}

struct WebPage: UIViewRepresentable {
    var html: String
    func makeUIView(context: Context) -> WKWebView {
        let v = WKWebView()
        v.isOpaque = false
        v.backgroundColor = .clear
        v.loadHTMLString(html, baseURL: nil)
        return v
    }
    func updateUIView(_ v: WKWebView, context: Context) {}
}

/// The page the sample's Agent built: weekly training volume.
enum FitnessPage {
    static let weeks: [Int] = [40, 55, 48, 62, 58, 70, 66, 82]
    static var html: String {
        let bars = weeks.enumerated().map { i, v in
            "<div class=b><i style='height:\(v)%'></i><span>W\(i + 1)</span></div>"
        }.joined()
        return """
        <!doctype html><meta name=viewport content='width=device-width,initial-scale=1'>
        <style>
        :root{color-scheme:light dark}
        body{font:17px -apple-system,system-ui;margin:0;padding:22px 20px;background:Canvas;color:CanvasText}
        h1{font-size:28px;margin:0 0 4px} p{margin:0;color:#8A8782}
        .card{margin-top:22px;padding:18px;border-radius:18px;background:color-mix(in srgb,CanvasText 5%,Canvas)}
        .chart{display:flex;align-items:flex-end;gap:10px;height:200px;margin-top:14px}
        .b{flex:1;height:100%;display:flex;flex-direction:column;justify-content:flex-end;align-items:center;gap:6px}
        .b i{display:block;width:100%;border-radius:6px 6px 2px 2px;background:#2a78d6}
        .b:last-child i{background:#1baf7a} .b span{font-size:12px;color:#8A8782}
        .stats{display:flex;gap:12px;margin-top:14px} .stats div{flex:1;padding:14px;border-radius:14px;background:color-mix(in srgb,CanvasText 5%,Canvas)}
        .stats b{display:block;font-size:24px}
        </style>
        <h1>我的健身</h1><p>最近 8 周训练量（kg）</p>
        <div class=card><b>每周训练量</b><div class=chart>\(bars)</div></div>
        <div class=stats><div><b>82 kg</b>本周</div><div><b>+105%</b>8 周涨幅</div><div><b>214</b>条记录</div></div>
        """
    }
}

// MARK: screen

private struct ScreenTab: View {
    @Environment(AppStore.self) private var store
    var c: Computer
    @State private var full = false
    @State private var publishNote = false

    var body: some View {
        Section {
            if !c.isCloud {
                ContentUnavailableView {
                    Label("Its screen stays on it", systemImage: "display")
                } description: {
                    Text("Phones see the screens of cloud computers. Publish this folder to the Cloud to watch Agents work from here.")
                } actions: {
                    Button("Publish to Cloud") { publishNote = true }.buttonStyle(.glassProminent)
                }
            } else if c.status == .asleep {
                ContentUnavailableView {
                    Label("\(c.name) is asleep", systemImage: "moon.zzz")
                } description: { Text("It wakes in a few seconds.") } actions: {
                    if store.capabilities.computerActions {
                        Button("Wake") { store.backend.wake(computerId: c.id) }.buttonStyle(.glassProminent)
                    }
                }
            } else if !c.status.isUp {
                VStack(spacing: 12) {
                    ProgressView()
                    Text(c.status.label).foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, minHeight: 180)
            } else {
                let mine = store.tookOver.contains(c.id)
                VStack(spacing: 14) {
                    ScreenWithControl(cid: c.id).clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
                    HStack(spacing: 6) {
                        Circle().fill(mine ? Color.orange : Color.green).frame(width: 7, height: 7)
                        Text(mine ? "You’re in control. Drag to move the pointer." :
                                store.isBusy(c.id) ? "An Agent is using it. Take over to use it yourself." : "Idle")
                            .font(.footnote).foregroundStyle(.secondary)
                        Spacer()
                    }
                    HStack(spacing: 10) {
                        Button {
                            if mine { store.tookOver.remove(c.id) } else { store.tookOver.insert(c.id) }
                        } label: {
                            Label(mine ? "Give Back" : "Take Over", systemImage: mine ? "arrow.uturn.backward" : "hand.raised.fill").frame(maxWidth: .infinity)
                        }
                        .buttonStyle(.glassProminent).tint(mine ? .orange : .accentColor)
                        Button { full = true } label: { Image(systemName: "arrow.up.left.and.arrow.down.right") }
                            .buttonStyle(.glass)
                    }
                    .controlSize(.large)
                }
                .padding(.vertical, 6)
                .listRowInsets(EdgeInsets(top: 12, leading: 12, bottom: 12, trailing: 12))
            }
        }
        .fullScreenCover(isPresented: $full) { FullScreenView(cid: c.id) }
        .alert("Publish to Cloud", isPresented: $publishNote) { Button("OK") {} } message: {
            Text("Open PuppyOne on \(c.name) and choose Publish to Cloud on a folder. It gets its own cloud computer.")
        }
    }
}

// MARK: history

private struct HistoryTab: View {
    @Environment(AppStore.self) private var store
    var c: Computer

    var body: some View {
        let all = store.backend.sampleCommits(computerId: c.id)
        if all.isEmpty {
            Section { ContentUnavailableView("No versions yet", systemImage: "clock.arrow.circlepath", description: Text("Every time an Agent finishes, a version is saved here.")) }
        }
        ForEach(days(all), id: \.self) { day in
            Section(day) {
                ForEach(all.filter { $0.day == day }) { k in
                    NavigationLink(value: Route.commit(c.id, k.id)) { CommitRow(k: k) }
                }
            }
        }
    }
    private func days(_ ks: [Commit]) -> [String] { ks.map(\.day).reduce(into: []) { if !$0.contains($1) { $0.append($1) } } }
}

private struct CommitRow: View {
    var k: Commit
    var body: some View {
        HStack(spacing: 12) {
            Author(a: k.a, size: 24)
            VStack(alignment: .leading, spacing: 2) {
                Text(k.msg).lineLimit(1)
                Text("\(k.tm) · \(k.files.count) file\(k.files.count == 1 ? "" : "s")").font(.footnote).foregroundStyle(.secondary)
            }
            Spacer(minLength: 6)
            Counts(add: k.files.map(\.add).reduce(0, +), del: k.files.map(\.del).reduce(0, +))
        }
    }
}

struct Author: View {
    @Environment(AppStore.self) private var store
    var a: String
    var size: CGFloat
    var body: some View {
        if let kind = AgentKind(rawValue: a) { AgentMark(kind: kind, size: size) } else { Avatar(name: store.user.name, size: size) }
    }
}

struct Counts: View {
    var add: Int
    var del: Int
    var body: some View {
        HStack(spacing: 6) {
            if add > 0 { Text("+\(add)").foregroundStyle(.green) }
            if del > 0 { Text("−\(del)").foregroundStyle(.red) }
        }
        .font(.footnote.monospacedDigit())
    }
}

private struct ChangesTab: View {
    @Environment(AppStore.self) private var store
    var c: Computer
    var body: some View {
        let ch = store.backend.sampleChanges(computerId: c.id)
        Section {
            if ch.isEmpty { Text("Nothing changed since the last save").foregroundStyle(.secondary) }
            ForEach(ch, id: \.path) { f in
                NavigationLink(value: Route.diff(c.id, nil, f.path)) { ChangeRow(f: f) }
            }
        } header: {
            Text("Not saved yet")
        } footer: {
            Text("On your own computer, PuppyOne shows what Agents changed in git. Save them from PuppyOne on \(c.name).")
        }
    }
}

struct ChangeRow: View {
    var f: FileChange
    var body: some View {
        HStack(spacing: 12) {
            Text(f.st).font(.caption.weight(.bold).monospaced())
                .foregroundStyle(f.st == "A" ? .green : f.st == "D" ? .red : .orange)
                .frame(width: 22, height: 22)
                .background(RoundedRectangle(cornerRadius: 6).fill((f.st == "A" ? Color.green : f.st == "D" ? Color.red : Color.orange).opacity(0.14)))
            VStack(alignment: .leading, spacing: 1) {
                Text(f.path.split(separator: "/").last.map(String.init) ?? f.path).lineLimit(1)
                if f.path.contains("/") { Text(f.path.split(separator: "/").dropLast().joined(separator: "/")).font(.footnote).foregroundStyle(.secondary) }
            }
            Spacer(minLength: 6)
            Counts(add: f.add, del: f.del)
        }
    }
}

/// One saved version: which chat made it, what it touched, and a way back.
struct CommitView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    var cid: String
    var id: String
    @State private var confirm = false

    var body: some View {
        if let k = store.backend.sampleCommits(computerId: cid).first(where: { $0.id == id }) {
            List {
                Section {
                    VStack(alignment: .leading, spacing: 8) {
                        Text(k.msg).font(.title3.weight(.semibold))
                        HStack(spacing: 8) {
                            Author(a: k.a, size: 18)
                            Text("\(AgentKind(rawValue: k.a)?.name ?? "You") · \(k.day) \(k.tm)").font(.subheadline).foregroundStyle(.secondary)
                        }
                    }
                    .padding(.vertical, 4)
                    if let chatId = k.chat, let ch = store.chat(chatId) {
                        NavigationLink(value: Route.chat(chatId)) { Label(ch.t, systemImage: "bubble.left").lineLimit(1) }
                    }
                }
                Section("\(k.files.count) changed") {
                    ForEach(k.files, id: \.path) { f in
                        NavigationLink(value: Route.diff(cid, id, f.path)) { ChangeRow(f: f) }
                    }
                }
                Section {
                    Button("Go Back to Before This") { confirm = true }
                }
            }
            .navigationTitle(k.tm)
            .navigationBarTitleDisplayMode(.inline)
            .confirmationDialog("Go back to before “\(k.msg)”?", isPresented: $confirm, titleVisibility: .visible) {
                Button("Go Back") { store.backend.restoreCommit(computerId: cid, commitId: id); dismiss() }
            } message: { Text("This saves a new version that undoes it. Nothing is lost.") }
        }
    }
}

struct DiffView: View {
    @Environment(AppStore.self) private var store
    var cid: String
    var commit: String?
    var path: String

    var body: some View {
        let f = (commit.flatMap { c in store.backend.sampleCommits(computerId: cid).first { $0.id == c }?.files } ?? store.backend.sampleChanges(computerId: cid)).first { $0.path == path }
        let lines = store.backend.sampleDiff(path: path, add: f?.add ?? 3, del: f?.del ?? 1)
        ScrollView([.vertical, .horizontal]) {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(lines.enumerated()), id: \.offset) { _, l in DiffRow(line: l) }
            }
            .font(.system(.footnote, design: .monospaced))
            .padding(.vertical, 12)
        }
        .navigationTitle(path.split(separator: "/").last.map(String.init) ?? path)
        .navigationSubtitle(path)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { ToolbarItem(placement: .topBarTrailing) { Counts(add: f?.add ?? 0, del: f?.del ?? 0) } }
    }
}

private struct DiffRow: View {
    var line: DiffLine
    var body: some View {
        let tint: Color? = line.kind == "+" ? .green : line.kind == "-" ? .red : nil
        Text(line.kind == "@" ? line.text : line.kind + " " + line.text)
            .foregroundStyle(line.kind == "@" ? AnyShapeStyle(.secondary) : AnyShapeStyle(tint ?? .primary))
            .padding(.horizontal, 16).padding(.vertical, 2)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(tint?.opacity(0.1) ?? .clear)
    }
}

// MARK: settings

private struct SettingsTab: View {
    @Environment(AppStore.self) private var store
    var c: Computer
    var rename: () -> Void
    var look: () -> Void
    var restart: () -> Void
    var delete: () -> Void

    var body: some View {
        let canAct = store.capabilities.computerActions
        Section {
            if canAct {
                Button(action: rename) { LabeledContent("Name", value: c.name) }.tint(.primary)
                Button(action: look) {
                    LabeledContent("Look") { ComputerMark(c, size: 26) }
                }
                .tint(.primary)
            } else {
                LabeledContent("Name", value: c.name)
                LabeledContent("Look") { ComputerMark(c, size: 26) }
            }
        }
        if c.isCloud {
            if canAct {
                Section {
                    LabeledContent("Size", value: c.size ?? "")
                    LabeledContent("Region", value: c.region ?? "")
                    Picker("Sleep After", selection: Binding(get: { c.sleepAfter ?? "1 hour" }, set: { store.backend.setSleepAfter(computerId: c.id, $0) })) {
                        ForEach(["15 minutes", "1 hour", "4 hours", "Never"], id: \.self) { Text($0) }
                    }
                } footer: { Text("It sleeps when no Agent has worked on it for this long. Sending a message wakes it.") }
                Section {
                    LabeledContent("Status") { HStack(spacing: 6) { StatusDot(status: c.status); Text(c.status.label) } }
                    if c.status == .asleep { Button("Wake") { store.backend.wake(computerId: c.id) } }
                    else { Button("Sleep Now") { store.backend.sleep(computerId: c.id) }.disabled(!c.status.isUp) }
                    Button("Restart…", action: restart).disabled(!c.status.isUp)
                }
                Section { Button("Delete Computer…", role: .destructive, action: delete) }
            } else {
                Section {
                    if let size = c.size, !size.isEmpty { LabeledContent("Size", value: size) }
                    if let region = c.region, !region.isEmpty { LabeledContent("Region", value: region) }
                    LabeledContent("Status") { HStack(spacing: 6) { StatusDot(status: c.status); Text(c.status.label) } }
                } footer: {
                    Text("Rename, sleep or delete it in PuppyOne on your Mac or PC.")
                }
            }
        } else {
            Section {
                LabeledContent("System", value: c.hw ?? "")
                LabeledContent("Status", value: c.statusText)
            } footer: {
                Text(canAct
                    ? "Your own computer. Agents work on it while PuppyOne is open there."
                    : "Rename, sleep or delete it in PuppyOne on your Mac or PC.")
            }
            if canAct {
                Section { Button("Remove from PuppyOne…", role: .destructive, action: delete) }
            }
        }
    }
}

/// Shape and colour: twelve computers, twelve quiet colours.
struct LookPicker: View {
    @Environment(AppStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    var cid: String
    @State private var shape = ""
    @State private var color = ""

    var body: some View {
        NavigationStack {
            LookGrid(shape: $shape, color: $color)
                .navigationTitle("Look")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button(role: .cancel) { dismiss() } }
                    ToolbarItem(placement: .confirmationAction) {
                        Button(role: .confirm) { store.backend.setLook(computerId: cid, shape: shape, color: color); dismiss() }
                    }
                }
        }
        .onAppear { if let c = store.computer(cid) { shape = c.shape; color = c.color } }
    }
}

struct LookGrid: View {
    @Environment(AppStore.self) private var store
    @Binding var shape: String
    @Binding var color: String

    var body: some View {
        ScrollView {
            VStack(spacing: 22) {
                ComputerMark(shape: shape, color: color, size: 72).padding(.top, 8)
                Text(store.shape(shape)?.nick ?? "").font(.footnote).foregroundStyle(.secondary)
                LazyVGrid(columns: Array(repeating: GridItem(.flexible()), count: 6), spacing: 12) {
                    ForEach(store.shapeOrder, id: \.self) { s in
                        Button { shape = s } label: {
                            ComputerMark(shape: s, color: color, size: 34)
                                .frame(width: 50, height: 50)
                                .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(s == shape ? Color.accentColor.opacity(0.15) : .clear))
                        }
                        .buttonStyle(.plain)
                    }
                }
                LazyVGrid(columns: Array(repeating: GridItem(.flexible()), count: 6), spacing: 14) {
                    ForEach(store.quietColors, id: \.self) { col in
                        Button { color = col } label: {
                            Circle().fill(Color(hex: col)).frame(width: 34, height: 34)
                                .overlay { if col == color { Circle().strokeBorder(.background, lineWidth: 3).padding(3) } }
                                .overlay { if col == color { Circle().strokeBorder(Color(hex: col), lineWidth: 2).padding(-3) } }
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
            .padding(20)
        }
    }
}
