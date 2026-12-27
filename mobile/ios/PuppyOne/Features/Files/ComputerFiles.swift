import SwiftUI

// A computer's Files, in desktop's file-browser look: one folder at a time as flat rows, each file one of desktop's
// desk-object tiles, when it last changed on the right. A folder opens in place; the path above goes back up.
// Files come from the core (a cloud computer's live Workspace, opening it may wake it) or the sample.

func pathComponents(_ path: String) -> [String] { path.split(separator: "/").map(String.init) }

/// One file or folder as Explore lists it.
struct FileItem: Hashable, Identifiable {
    var name: String
    /// The tile: `folder`, `folder-empty`, or the format registry's kind.
    var kind: String
    var folder: Bool
    var when: String
    var grant: String? = nil
    var id: String { grant ?? name }
}

extension FileItem {
    init(core e: FileEntry) {
        name = e.name
        folder = e.folder
        kind = e.folder ? (e.empty == true ? "folder-empty" : "folder") : e.kind
        when = e.modifiedText
    }

    init(sample n: FileNode) {
        name = n.n
        folder = n.isFolder
        kind = n.isFolder ? ((n.kids ?? []).isEmpty ? "folder-empty" : "folder") : Self.kind(ext: n.ext)
        when = n.d
    }

    /// The sample names files only; the core's format registry would say the same for these.
    static func kind(ext: String) -> String {
        switch ext {
        case "md", "markdown": "markdown"
        case "html", "htm": "html"
        case "js", "ts", "py", "rs", "css", "toml", "swift", "sh": "code"
        case "json": "json"
        case "csv": "spreadsheet"
        case "xlsx", "xls": "excel"
        case "docx", "doc": "word"
        case "pptx", "key": "presentation"
        case "png", "jpg", "jpeg", "gif", "heic": "image"
        case "mov", "mp4": "video"
        case "mp3", "wav", "m4a": "audio"
        case "pdf": "pdf"
        case "zip", "tar", "gz": "archive"
        case "contextmap": "context-map"
        case "txt", "log": "text"
        default: "file"
        }
    }
}

/// A computer's Files tab: one folder at a time, starting in its first folder; the path goes back up, and History
/// (Changes, on your own computer) is at the top right. The folder is kept per computer, so it is still there
/// after a chat or another tab.
struct ComputerFiles: View {
    @Environment(AppStore.self) private var store
    var c: Computer
    /// The box's search: what to keep of the open folder (by name).
    var query = ""
    let refreshID: Int
    let region: FileSwipeRegion
    @State private var rootError: String?

    private var files: WorkspaceFiles { store.workspace(c.id).files }

    var body: some View {
        let path = store.navigator.filesPath[c.id]
        VStack(alignment: .leading, spacing: 0) {
            TabStrip(tab: .files) {
                HStack(spacing: 12) {
                    if let path, files.ready {
                        FolderLocation(parts: c.displayPath(path)) { depth in go(Array(path.prefix(depth))) }
                    }
                    if c.status != .creating && !c.isPersonalComputer {
                        NavigationLink(value: Route.history(c.id)) {
                            ViewThatFits(in: .horizontal) {
                                Label(c.isCloud ? "History" : "Changes", systemImage: "clock.arrow.circlepath")
                                    .fixedSize()
                                Image(systemName: "clock.arrow.circlepath")
                            }
                            .frame(minWidth: 44, minHeight: 44)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(c.isCloud ? "History" : "Changes")
                        .accessibilityIdentifier("computer-history")
                    }
                }
            }
            .onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).maxY } action: { region.top = $0 }
            if c.paused {
                Notice(title: "Access paused", text: "Resume computer access on \(c.name).")
            } else if c.noPaths && c.status.isUp {
                Notice(title: "No folders shared", text: "Share a folder on \(c.name) to browse its files here.")
            } else if c.status == .offline {
                Notice(title: "\(c.name) is offline", text: "Files show again when it’s back. Last seen \(c.seen ?? "a while ago").")
            } else if c.status == .creating {
                Notice(title: "Setting up \(c.name)…", text: nil, busy: true)
            } else if !files.ready {
                FilesWaiting(cid: c.id, name: c.name)
            } else if let path {
                FolderContents(cid: c.id, path: path, query: query, refreshID: refreshID) { name in go(path + [name]) }
                    .id(ObjectIdentifier(files.cache))
                    .id(c.isPersonalComputer ? [c.id] + c.folderLabels.keys.sorted() + path : path)
                    .transition(.opacity)
            } else if let rootError {
                Notice(title: "Couldn’t read files", text: rootError, retry: { Task { await start() } })
            } else {
                Ring().frame(maxWidth: .infinity).padding(.top, 120)
            }
        }
        .task(id: OpenRequest(state: files.state, refreshID: refreshID, online: c.status.isUp)) {
            if store.capabilities.remoteFiles && (files.state ?? .closed) == .closed {
                files.open()
            } else if files.ready && store.navigator.filesPath[c.id] == nil {
                await start()
            }
        }
    }

    private struct OpenRequest: Equatable {
        let state: FilesState?
        let refreshID: Int
        let online: Bool
    }

    private func go(_ path: [String]) {
        withAnimation(.snappy) { store.navigator.showFolder(path, on: c.id) }
    }

    /// Into the first folder, as desktop opens a computer's first folder.
    private func start() async {
        if c.isPersonalComputer {
            guard c.status.isUp, !c.paused, !Task.isCancelled else { return }
            store.navigator.filesPath[c.id] = c.entryFolder.map { [$0] } ?? []
            return
        }
        do {
            let root = try await files.rows([])
            guard !Task.isCancelled, store.directory.computer(c.id) != nil, store.navigator.filesPath[c.id] == nil else { return }
            rootError = nil
            store.navigator.filesPath[c.id] = root.first(where: \.folder).map { [$0.name] } ?? []
        } catch {
            if !Task.isCancelled { rootError = (error as? MobileError).map(\.text) ?? error.localizedDescription }
        }
    }
}

/// A folder anywhere (from a file's “Show in Folder”): the same rows, on a page of its own.
struct FolderPage: View {
    @Environment(AppStore.self) private var store
    var cid: String
    var path: [String]

    private var files: WorkspaceFiles { store.workspace(cid).files }

    var body: some View {
        let name = store.directory.computer(cid)?.name ?? ""
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                if !files.ready {
                    FilesWaiting(cid: cid, name: name)
                } else {
                    PathRow(parts: [name] + (store.directory.computer(cid)?.displayPath(path) ?? path), back: nil).padding(.bottom, 10)
                    FolderContents(cid: cid, path: path) { sub in store.navigator.path.append(.folder(cid, path + [sub])) }
                        .id(ObjectIdentifier(files.cache))
                }
            }
            .padding(.top, 6)
        }
        .rememberingScroll(for: .folder(cid, path), in: files, navigator: store.navigator)
        .background(PO.canvas)
        .overlay(alignment: .bottomTrailing) {
            if files.ready { EditWithAI(cid: cid, path: path, folder: true) }
        }
        .task(id: files.state) {
            if store.capabilities.remoteFiles && (files.state ?? .closed) == .closed { files.open() }
        }
        .navigationTitle(store.directory.computer(cid)?.displayPath(path).last ?? name)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if store.capabilities.terminal {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { store.navigator.path.append(.terminal(cid, path.joined(separator: "/"))) } label: { Image(systemName: "apple.terminal") }
                }
            }
            ToolbarItem(placement: .topBarTrailing) {
                if let c = store.directory.computer(cid), c.canChatHere(path) {
                    Button { store.navigator.startNewChat(cid, folder: c.chatRoot(path)) } label: {
                        Label("New Chat Here", systemImage: "square.and.pencil")
                    }
                }
            }
        }
    }
}

/// One folder's files and folders as flat rows. Folders call `enter`; files open their own page.
private struct FolderContents: View {
    @Environment(AppStore.self) private var store
    var cid: String
    var path: [String]
    var query = ""
    var refreshID = 0
    var enter: (String) -> Void
    @State private var uncachedRows: [FileItem]?
    @State private var error: String?

    private var files: WorkspaceFiles { store.workspace(cid).files }

    var body: some View {
        // Keep one task owner when the spinner is replaced by the list or a warning.
        VStack(alignment: .leading, spacing: 0) {
            if let all = files.cache.rows(cid, path) ?? uncachedRows {
                if let error { CachedReadWarning(error: error) { await load() } }
                let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
                let items = q.isEmpty ? all : all.filter { $0.name.localizedCaseInsensitiveContains(q) }
                if !q.isEmpty {
                    Text("\(items.count) of \(all.count) in \(store.directory.computer(cid)?.displayPath(path).last ?? "")").font(PO.note).foregroundStyle(PO.subtle)
                        .padding(.horizontal, 24).padding(.bottom, 4)
                        .accessibilityIdentifier("files-found")
                }
                if all.isEmpty {
                    Notice(title: path.count < 2 ? "No files yet" : "Empty folder",
                           text: path.count < 2 ? "Files Agents make here show up here." : nil)
                } else {
                    LazyVStack(spacing: 0) {
                        ForEach(items) { item in
                            if item.folder {
                                Button { enter(item.id) } label: { FileItemRow(item: item) }
                                    .buttonStyle(FlatRowStyle())
                                    .accessibilityLabel(item.name)
                                    .accessibilityValue(item.when)
                            } else {
                                NavigationLink(value: Route.file(cid, path + [item.name])) { FileItemRow(item: item) }
                                    .buttonStyle(FlatRowStyle())
                                    .accessibilityIdentifier("file-\(item.name)")
                            }
                        }
                    }
                }
            } else if let error {
                Notice(title: "Couldn’t read this folder", text: error, retry: { Task { await load() } })
            } else {
                Ring().frame(maxWidth: .infinity).padding(.top, 120)
            }
        }
        .task(id: refreshID) { await load() }
    }

    private func load() async {
        let cache = files.cache
        do {
            let rows = try await files.rows(path)
            guard !Task.isCancelled, cache === files.cache else { return }
            uncachedRows = cache.rows(cid, path) == nil ? rows : nil
            error = nil
        } catch {
            guard !Task.isCancelled, cache === files.cache else { return }
            self.error = (error as? MobileError).map(\.text) ?? error.localizedDescription
        }
    }
}

struct CachedReadWarning: View {
    let error: String
    let retry: () async -> Void

    var body: some View {
        HStack {
            Label("Couldn’t refresh. Showing the last copy.", systemImage: "exclamationmark.circle")
                .accessibilityHint(error)
            Spacer()
            Button("Retry") { Task { await retry() } }
        }
        .font(.footnote)
        .padding(.horizontal, 20).padding(.vertical, 6)
        .background(PO.canvas)
    }
}

struct FileItemRow: View {
    var item: FileItem
    var body: some View {
        ComputerListRow(title: Text(item.name), truncation: .middle) {
            FileTile(kind: item.kind, size: 30)
        } trailing: {
            Text(item.when).monospacedDigit()
        }
        .foregroundStyle(PO.ink)
    }
}

/// Where you are: the computer, then each folder; tap one to go back up to it.
struct PathRow: View {
    var parts: [String]
    var horizontalPadding: CGFloat = 22
    /// Called with how many folders to keep; nil when the path is only for reading.
    var back: (@MainActor (Int) -> Void)?

    var body: some View {
        // Short paths sit on the left; a long one scrolls, showing its end (where you are).
        ViewThatFits(in: .horizontal) {
            crumbs.frame(maxWidth: .infinity, alignment: .leading)
            ScrollView(.horizontal) { crumbs }
                .scrollIndicators(.hidden)
                .defaultScrollAnchor(.trailing)
        }
    }

    private var crumbs: some View {
        HStack(spacing: 6) {
            // ViewThatFits can evaluate the previous path off the main actor during navigation.
            ForEach(Array(parts.enumerated()), id: \.offset) { @Sendable [count = parts.count, back] i, part in
                if i > 0 { Text("/").foregroundStyle(PO.subtle.opacity(0.6)) }
                let here = i == count - 1
                if let back, !here {
                    Button(part) { back(i) }.foregroundStyle(PO.subtle)
                } else {
                    Text(part).foregroundStyle(here ? PO.ink : PO.subtle).fontWeight(here ? .medium : .regular)
                }
            }
        }
        .buttonStyle(.plain)
        .font(PO.note)
        .lineLimit(1)
        .fixedSize()
        .padding(.horizontal, horizontalPadding)
    }
}

/// Opening a cloud computer's files: what desktop says while it wakes it, or why it couldn't.
struct FilesWaiting: View {
    @Environment(AppStore.self) private var store
    var cid: String
    var name: String

    private var files: WorkspaceFiles { store.workspace(cid).files }

    var body: some View {
        switch files.state ?? .closed {
        case .failed(let message):
            Notice(title: "Couldn’t open files", text: message, retry: { files.open(again: true) })
        case .opening(let stage):
            Notice(title: nil, text: stage.isEmpty ? String(localized: "Opening \(name)…") : stage, busy: true)
        default:
            Notice(title: nil, text: String(localized: "Opening \(name)…"), busy: true)
        }
    }
}

/// A quiet message in the middle of a page: a ring while waiting, words, and a way on.
struct Notice: View {
    var title: String?
    var text: String?
    var busy = false
    var retry: (() -> Void)?

    var body: some View {
        VStack(spacing: 2) {
            if busy { Ring().padding(.bottom, 12) }
            if let title { Text(title).foregroundStyle(PO.ink) }
            if let text { Text(text).foregroundStyle(busy ? PO.muted : PO.subtle) }
            if let retry {
                Button("Try Again", action: retry).buttonStyle(QuietButtonStyle()).padding(.top, 16)
            }
        }
        .font(PO.text)
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity)
        .padding(.horizontal, 32)
        .padding(.top, 150)
    }
}

/// A file the phone can't show: its tile and name, and the way on.
struct NoPreview: View {
    var name: String
    var kind: String
    var detail: String?

    var body: some View {
        VStack(spacing: 2) {
            FileTile(kind: kind, size: 64).padding(.bottom, 14)
            Text(name).font(PO.title).foregroundStyle(PO.ink).lineLimit(2)
            if let detail { Text(detail).foregroundStyle(PO.subtle) }
            Text("No preview on the phone.").foregroundStyle(PO.subtle)
        }
        .font(PO.text)
        .multilineTextAlignment(.center)
        .padding(.horizontal, 32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
