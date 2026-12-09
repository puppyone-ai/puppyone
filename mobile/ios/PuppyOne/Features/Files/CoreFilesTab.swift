import SwiftUI

// A computer's files through the shared core, read the way desktop reads them:
// files live from its Cloud Workspace (opening them may wake it).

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

func pathComponents(_ path: String) -> [String] { path.split(separator: "/").map(String.init) }

private func sizeText(_ e: FileEntry) -> String {
    if e.folder { return e.empty == true ? String(localized: "Empty") : "" }
    return e.sizeText
}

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
struct OpeningState: View {
    @Environment(AppStore.self) private var store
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
    @Environment(AppStore.self) private var store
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
                        NavigationLink(value: n.folder ? Route.folder(c.id, pathComponents(n.path)) : Route.file(c.id, pathComponents(n.path))) {
                            EntryRow(entry: n)
                        }
                        .padding(.leading, 36)
                    }
                } else {
                    ProgressView().frame(maxWidth: .infinity).padding(.leading, 36)
                }
            }
        } else {
            NavigationLink(value: Route.file(c.id, pathComponents(e.path))) { EntryRow(entry: e) }
        }
    }

    private func load() async {
        guard let files = store.backend.files else { return }
        do {
            let rows = try await files.listFiles(computerId: c.id, path: "")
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
        guard let files = store.backend.files else { return }
        if let rows = try? await files.listFiles(computerId: c.id, path: path) { kids[path] = rows }
    }
}

/// A folder anywhere below the top level.
struct CoreFolderView: View {
    @Environment(AppStore.self) private var store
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
                    NavigationLink(value: k.folder ? Route.folder(cid, pathComponents(k.path)) : Route.file(cid, pathComponents(k.path))) { EntryRow(entry: k) }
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
        .navigationSubtitle(store.directory.computer(cid)?.name ?? "")
        .toolbar {
            ToolbarItem(placement: .bottomBar) {
                Button { store.navigator.startNewChat(cid, folder: path.joined(separator: "/")) } label: {
                    Label("New Chat Here", systemImage: "square.and.pencil").labelStyle(.titleAndIcon)
                }
            }
        }
    }

    private func load() async {
        guard let files = store.backend.files else { return }
        do {
            rows = try await files.listFiles(computerId: cid, path: path.joined(separator: "/"))
            error = nil
        } catch {
            self.error = (error as? MobileError).map(\.text) ?? error.localizedDescription
        }
    }
}
