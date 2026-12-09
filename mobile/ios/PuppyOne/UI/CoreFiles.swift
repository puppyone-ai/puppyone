import PDFKit
import SwiftUI

// A computer's files and saved versions through the shared core, read the way desktop reads them:
// files live from its Cloud Workspace (opening them may wake it), saved versions from the Control Plane.

extension Store {
    /// Opens the computer's files unless they're open; `again` reopens them.
    func openFiles(_ cid: String, again: Bool = false) {
        guard let core else { return }
        core.openFiles(computerId: cid, again: again)
        filesState[cid] = core.filesState(computerId: cid)
    }
}

/// Folder, then kind, as the format registry names it.
func fileSymbol(kind: String) -> String {
    switch kind {
    case "folder": "folder.fill"
    case "markdown": "doc.text"
    case "html": "globe"
    case "code": "curlybraces"
    case "spreadsheet": "tablecells"
    case "image": "photo"
    case "video": "film"
    case "audio": "waveform"
    case "pdf": "doc.richtext"
    case "archive": "doc.zipper"
    case "app": "app.dashed"
    case "text": "doc.plaintext"
    default: "doc"
    }
}

private func sizeText(_ e: FileEntry) -> String {
    if e.folder { return e.empty == true ? String(localized: "Empty") : "" }
    return e.size.map { ByteCountFormatter.string(fromByteCount: Int64($0), countStyle: .file) } ?? ""
}

private func components(_ path: String) -> [String] { path.split(separator: "/").map(String.init) }

struct EntryRow: View {
    var entry: FileEntry
    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: fileSymbol(kind: entry.kind))
                .font(.system(size: entry.folder ? 19 : 17))
                .foregroundStyle(entry.folder ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.secondary))
                .frame(width: 26)
            Text(entry.name).lineLimit(1)
            Spacer(minLength: 8)
            Text(sizeText(entry)).foregroundStyle(.secondary)
        }
    }
}

/// Opening the computer's files: desktop's stage line, its failure and a retry.
private struct OpeningState: View {
    @Environment(Store.self) private var store
    var cid: String
    var body: some View {
        switch store.filesState[cid] ?? .closed {
        case .failed(let message):
            ContentUnavailableView {
                Label("Couldn’t Open Files", systemImage: "exclamationmark.triangle")
            } description: { Text(message) } actions: {
                Button("Try Again") { store.openFiles(cid, again: true) }.buttonStyle(.glassProminent)
            }
        case .opening(let stage):
            VStack(spacing: 12) {
                ProgressView()
                Text(stage).foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity, minHeight: 160)
        default:
            ProgressView().frame(maxWidth: .infinity, minHeight: 160)
        }
    }
}

/// The Files tab: the computer's top level; its folders open in place.
struct CoreFilesTab: View {
    @Environment(Store.self) private var store
    var c: Computer
    @State private var root: [FileEntry]?
    @State private var kids: [String: [FileEntry]] = [:]
    @State private var opened: Set<String> = []
    @State private var error: String?

    var body: some View {
        let state = store.filesState[c.id] ?? .closed
        Group {
            if state != .ready {
                Section { OpeningState(cid: c.id) }
            } else if let root {
                if root.isEmpty {
                    Section { ContentUnavailableView("No files yet", systemImage: "folder", description: Text("Files Agents make on \(c.name) show here.")) }
                } else {
                    Section { ForEach(root, id: \.path) { e in rootRow(e) } }
                }
            } else if let error {
                Section {
                    ContentUnavailableView {
                        Label("Couldn’t Read Files", systemImage: "exclamationmark.triangle")
                    } description: { Text(error) } actions: {
                        Button("Try Again") { Task { await load() } }.buttonStyle(.glassProminent)
                    }
                }
            } else {
                Section { ProgressView().frame(maxWidth: .infinity, minHeight: 160) }
            }
        }
        .task(id: state) {
            switch state {
            case .ready: await load()
            case .closed: store.openFiles(c.id)
            default: break
            }
        }
    }

    @ViewBuilder private func rootRow(_ e: FileEntry) -> some View {
        if e.folder {
            let isOpen = opened.contains(e.path)
            Button {
                withAnimation { if isOpen { opened.remove(e.path) } else { opened.insert(e.path) } }
                if !isOpen && kids[e.path] == nil { Task { await loadKids(e.path) } }
            } label: {
                HStack(spacing: 12) {
                    Image(systemName: "folder.fill").font(.system(size: 20)).foregroundStyle(Color.accentColor).frame(width: 26)
                    Text(e.name).foregroundStyle(.primary).lineLimit(1)
                    Spacer()
                    if let k = kids[e.path] { Text("\(k.count) item\(k.count == 1 ? "" : "s")").foregroundStyle(.secondary) }
                    Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(.tertiary)
                        .rotationEffect(.degrees(isOpen ? 90 : 0))
                }
            }
            if isOpen {
                if let k = kids[e.path] {
                    ForEach(k, id: \.path) { n in
                        NavigationLink(value: n.folder ? Route.folder(c.id, components(n.path)) : Route.file(c.id, components(n.path))) {
                            EntryRow(entry: n)
                        }
                        .padding(.leading, 36)
                    }
                } else {
                    ProgressView().frame(maxWidth: .infinity).padding(.leading, 36)
                }
            }
        } else {
            NavigationLink(value: Route.file(c.id, components(e.path))) { EntryRow(entry: e) }
        }
    }

    private func load() async {
        guard let core = store.core else { return }
        do {
            let rows = try await core.listFiles(computerId: c.id, path: "")
            root = rows
            error = nil
            // The first folder starts open, as on the sample.
            if opened.isEmpty, let first = rows.first(where: \.folder) {
                opened.insert(first.path)
                await loadKids(first.path)
            }
            for p in opened where p != rows.first(where: \.folder)?.path { await loadKids(p) }
        } catch {
            self.error = (error as? MobileError).map(\.text) ?? error.localizedDescription
        }
    }

    private func loadKids(_ path: String) async {
        guard let core = store.core else { return }
        if let rows = try? await core.listFiles(computerId: c.id, path: path) { kids[path] = rows }
    }
}

extension MobileError {
    var text: String {
        switch self {
        case .Configuration: String(localized: "This build has no account service.")
        case .SecureStorage: String(localized: "No secure storage for the sign-in on this device.")
        case .Failed(let reason): reason
        }
    }
}

/// A folder anywhere below the top level.
struct CoreFolderView: View {
    @Environment(Store.self) private var store
    var cid: String
    var path: [String]
    @State private var rows: [FileEntry]?
    @State private var error: String?

    var body: some View {
        let state = store.filesState[cid] ?? .closed
        List {
            if state != .ready {
                OpeningState(cid: cid)
            } else if let rows {
                if rows.isEmpty { ContentUnavailableView("Empty folder", systemImage: "folder") }
                ForEach(rows, id: \.path) { k in
                    NavigationLink(value: k.folder ? Route.folder(cid, components(k.path)) : Route.file(cid, components(k.path))) { EntryRow(entry: k) }
                }
            } else if let error {
                ContentUnavailableView("Couldn’t Read This Folder", systemImage: "exclamationmark.triangle", description: Text(error))
            } else {
                ProgressView().frame(maxWidth: .infinity, minHeight: 160)
            }
        }
        .refreshable { await load() }
        .task(id: state) {
            switch state {
            case .ready: await load()
            case .closed: store.openFiles(cid)
            default: break
            }
        }
        .navigationTitle(path.last ?? "")
        .navigationSubtitle(store.computer(cid)?.name ?? "")
        .toolbar {
            ToolbarItem(placement: .bottomBar) {
                Button { store.startNewChat(cid, folder: path.joined(separator: "/")) } label: {
                    Label("New Chat Here", systemImage: "square.and.pencil").labelStyle(.titleAndIcon)
                }
            }
        }
    }

    private func load() async {
        guard let core = store.core else { return }
        do { rows = try await core.listFiles(computerId: cid, path: path.joined(separator: "/")); error = nil }
        catch { self.error = (error as? MobileError).map(\.text) ?? error.localizedDescription }
    }
}

/// A file: Markdown reads, web pages render, images and PDFs show, code shows its lines.
struct CoreFileView: View {
    @Environment(Store.self) private var store
    var cid: String
    var path: [String]
    @State private var content: FileContent?
    @State private var error: String?

    var body: some View {
        let state = store.filesState[cid] ?? .closed
        Group {
            if state != .ready {
                List { OpeningState(cid: cid) }
            } else if let content {
                view(content)
            } else if let error {
                ContentUnavailableView("Couldn’t Open This File", systemImage: "exclamationmark.triangle", description: Text(error))
            } else {
                ProgressView()
            }
        }
        .task(id: state) {
            switch state {
            case .ready: await load()
            case .closed: store.openFiles(cid)
            default: break
            }
        }
        .navigationTitle(path.last ?? "")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Button(action: askAbout) { Label("Ask About This File", systemImage: "bubble.left") }
                    if case .text(let text, _, _) = content {
                        ShareLink(item: text) { Label("Share", systemImage: "square.and.arrow.up") }
                    }
                    Button { store.path.append(.folder(cid, Array(path.dropLast()))) } label: { Label("Show in Folder", systemImage: "folder") }
                        .disabled(path.count < 2)
                } label: { Image(systemName: "ellipsis") }
            }
        }
    }

    @ViewBuilder private func view(_ content: FileContent) -> some View {
        switch content {
        case .text(let text, let kind, _):
            switch kind {
            case "markdown":
                ScrollView { BlocksView(blocks: MarkdownBlocks.parse(text)).frame(maxWidth: .infinity, alignment: .leading).padding(20) }
            case "html":
                WebPage(html: text).ignoresSafeArea(edges: .bottom)
            default:
                CodeLines(text: text)
            }
        case .bytes(let bytes, _, let kind):
            if kind == "pdf" {
                PDFPage(data: bytes).ignoresSafeArea(edges: .bottom)
            } else if let image = UIImage(data: bytes) {
                ScrollView([.vertical, .horizontal]) { Image(uiImage: image).resizable().scaledToFit().containerRelativeFrame(.horizontal) }
            } else {
                noPreview(kind)
            }
        case .noPreview(let kind):
            noPreview(kind)
        }
    }

    private func noPreview(_ kind: String) -> some View {
        ContentUnavailableView {
            Label(path.last ?? "File", systemImage: fileSymbol(kind: kind))
        } description: {
            Text("No preview on the phone. Ask an Agent about it.")
        } actions: {
            Button("Ask About This File", action: askAbout).buttonStyle(.glassProminent)
        }
    }

    private func load() async {
        guard let core = store.core else { return }
        do { content = try await core.readFile(computerId: cid, path: path.joined(separator: "/")); error = nil }
        catch { self.error = (error as? MobileError).map(\.text) ?? error.localizedDescription }
    }

    private func askAbout() {
        store.startNewChat(cid, folder: path.dropLast().joined(separator: "/"), text: "看一下 \(path.last ?? "")：")
    }
}

/// Code and plain text, numbered; long files draw lazily.
private struct CodeLines: View {
    var text: String
    var body: some View {
        let lines = text.components(separatedBy: "\n")
        let width = CGFloat(String(lines.count).count) * 9 + 6
        ScrollView([.vertical, .horizontal]) {
            LazyVStack(alignment: .leading, spacing: 3) {
                ForEach(Array(lines.enumerated()), id: \.offset) { i, l in
                    HStack(alignment: .firstTextBaseline, spacing: 14) {
                        Text("\(i + 1)").foregroundStyle(.tertiary).frame(width: width, alignment: .trailing)
                        Text(l.isEmpty ? " " : l).textSelection(.enabled).fixedSize()
                    }
                }
            }
            .font(.system(.footnote, design: .monospaced))
            .padding(16)
        }
    }
}

private struct PDFPage: UIViewRepresentable {
    var data: Data
    func makeUIView(context: Context) -> PDFView {
        let v = PDFView()
        v.autoScales = true
        v.document = PDFDocument(data: data)
        return v
    }
    func updateUIView(_ v: PDFView, context: Context) {}
}

// MARK: saved versions

private enum Day {
    static func of(_ d: Date) -> String {
        if Calendar.current.isDateInToday(d) { return String(localized: "Today") }
        if Calendar.current.isDateInYesterday(d) { return String(localized: "Yesterday") }
        return d.formatted(.dateTime.month(.abbreviated).day())
    }
}

extension VersionInfo {
    var date: Date? { createdAt.flatMap(Chat.parseDate) }
    var day: String { date.map(Day.of) ?? "" }
    var time: String { date?.formatted(date: .omitted, time: .shortened) ?? "" }
    /// Agents wear their mark; people their initial.
    var agent: AgentKind? {
        let w = who.lowercased()
        if w.contains("claude") { return .claude }
        if w.contains("codex") { return .codex }
        if w.contains("puppy") || w.contains("agent") { return .puppy }
        return nil
    }
}

private struct WhoMark: View {
    var v: VersionInfo
    var size: CGFloat
    var body: some View {
        if let kind = v.agent { AgentMark(kind: kind, size: size) } else { Avatar(name: v.who, size: size) }
    }
}

/// The History tab: every saved version, newest first, by day.
struct CoreHistoryTab: View {
    @Environment(Store.self) private var store
    var c: Computer
    @State private var list: VersionList?
    @State private var error: String?
    @State private var loadingMore = false

    var body: some View {
        Group {
            if let list {
                if list.versions.isEmpty {
                    Section { ContentUnavailableView("No versions yet", systemImage: "clock.arrow.circlepath", description: Text("Every time an Agent finishes, a version is saved here.")) }
                }
                ForEach(days(list.versions), id: \.self) { day in
                    Section(day) {
                        ForEach(list.versions.filter { $0.day == day }, id: \.id) { v in
                            NavigationLink(value: Route.commit(c.id, v.id)) { VersionRow(v: v) }
                        }
                    }
                }
                if list.hasMore {
                    Section {
                        Button { Task { await load(more: true) } } label: {
                            HStack { Text("Show Older Versions"); Spacer(); if loadingMore { ProgressView() } }
                        }
                        .disabled(loadingMore)
                    }
                }
            } else if let error {
                Section {
                    ContentUnavailableView {
                        Label("Couldn’t Read Versions", systemImage: "exclamationmark.triangle")
                    } description: { Text(error) } actions: {
                        Button("Try Again") { Task { await load(more: false) } }.buttonStyle(.glassProminent)
                    }
                }
            } else {
                Section { ProgressView().frame(maxWidth: .infinity, minHeight: 160) }
            }
        }
        .task(id: c.id) { await load(more: false) }
    }

    private func days(_ vs: [VersionInfo]) -> [String] { vs.map(\.day).reduce(into: []) { if !$0.contains($1) { $0.append($1) } } }

    private func load(more: Bool) async {
        guard let core = store.core else { return }
        loadingMore = more
        defer { loadingMore = false }
        do { list = try await core.versions(computerId: c.id, more: more); error = nil }
        catch { if !more { self.error = (error as? MobileError).map(\.text) ?? error.localizedDescription } }
    }
}

private struct VersionRow: View {
    var v: VersionInfo
    var body: some View {
        HStack(spacing: 12) {
            WhoMark(v: v, size: 24)
            VStack(alignment: .leading, spacing: 2) {
                Text(v.message.isEmpty ? String(localized: "Saved") : v.message).lineLimit(1)
                Text(v.time.isEmpty ? v.who : "\(v.time) · \(v.who)").font(.footnote).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer(minLength: 6)
            if v.current {
                Text("Now").font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                    .padding(.horizontal, 7).padding(.vertical, 2)
                    .background(Capsule().fill(.quaternary))
            }
        }
    }
}

/// One saved version: who saved it and which files it changed.
struct CoreVersionView: View {
    @Environment(Store.self) private var store
    var cid: String
    var id: String
    @State private var v: VersionInfo?
    @State private var error: String?

    var body: some View {
        Group {
            if let v {
                List {
                    Section {
                        VStack(alignment: .leading, spacing: 8) {
                            Text(v.message.isEmpty ? String(localized: "Saved") : v.message).font(.title3.weight(.semibold))
                            HStack(spacing: 8) {
                                WhoMark(v: v, size: 18)
                                Text("\(v.who) · \(v.day) \(v.time)").font(.subheadline).foregroundStyle(.secondary)
                            }
                        }
                        .padding(.vertical, 4)
                    }
                    Section("\(v.changes.count) changed") {
                        ForEach(v.changes, id: \.path) { f in
                            if f.kind == .deleted {
                                ChangedRow(f: f)
                            } else {
                                NavigationLink(value: Route.file(cid, components(f.path))) { ChangedRow(f: f) }
                            }
                        }
                    }
                }
                .navigationTitle(v.time)
            } else if let error {
                ContentUnavailableView("Couldn’t Read This Version", systemImage: "exclamationmark.triangle", description: Text(error))
            } else {
                ProgressView()
            }
        }
        .navigationBarTitleDisplayMode(.inline)
        .task(id: id) {
            guard let core = store.core else { return }
            do { v = try await core.version(computerId: cid, versionId: id) }
            catch { self.error = (error as? MobileError).map(\.text) ?? error.localizedDescription }
        }
    }
}

private struct ChangedRow: View {
    var f: ChangedFile
    var body: some View {
        let (mark, tint): (String, Color) = switch f.kind {
        case .added: ("A", .green)
        case .deleted: ("D", .red)
        case .modified: ("M", .orange)
        }
        HStack(spacing: 12) {
            Text(mark).font(.caption.weight(.bold).monospaced()).foregroundStyle(tint)
                .frame(width: 22, height: 22)
                .background(RoundedRectangle(cornerRadius: 6).fill(tint.opacity(0.14)))
            VStack(alignment: .leading, spacing: 1) {
                Text(f.path.split(separator: "/").last.map(String.init) ?? f.path).lineLimit(1)
                if f.path.contains("/") { Text(f.path.split(separator: "/").dropLast().joined(separator: "/")).font(.footnote).foregroundStyle(.secondary).lineLimit(1) }
            }
        }
    }
}
