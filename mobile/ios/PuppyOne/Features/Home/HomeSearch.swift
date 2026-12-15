import SwiftUI

/// Home's search: chats and files, in two sections.
struct SearchResults: View {
    @Environment(AppStore.self) private var store
    var query: String

    var body: some View {
        let q = query.lowercased()
        let chats = store.directory.allChats.filter { $0.t.lowercased().contains(q) || $0.turns.contains { $0.u.lowercased().contains(q) } }
        let files = store.directory.computers.flatMap { c in flatten(c.id, store.rootFolders(c.id), []).filter { $0.node.n.lowercased().contains(q) } }
        Section("Chats") {
            if chats.isEmpty { Text("No chats").foregroundStyle(.secondary) }
            ForEach(chats) { ch in NavigationLink(value: Route.chat(ch.id)) { ChatRow(chat: ch) } }
        }
        Section("Files") {
            if files.isEmpty { Text("No files").foregroundStyle(.secondary) }
            ForEach(files, id: \.key) { f in
                NavigationLink(value: f.node.isFolder ? Route.folder(f.cid, f.path) : Route.file(f.cid, f.path)) {
                    HStack(spacing: 12) {
                        FileTile(kind: FileItem(sample: f.node).kind, size: 28)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(f.node.n)
                            Text("\(store.directory.computer(f.cid)?.name ?? "") · \(f.path.dropLast().joined(separator: "/"))").font(.footnote).foregroundStyle(.secondary)
                        }
                    }
                }
            }
        }
    }

    struct Hit {
        var cid: String
        var path: [String]
        var node: FileNode
        var key: String { cid + ":" + path.joined(separator: "/") }
    }
    private func flatten(_ cid: String, _ nodes: [FileNode], _ base: [String]) -> [Hit] {
        nodes.flatMap { n in [Hit(cid: cid, path: base + [n.n], node: n)] + flatten(cid, n.kids ?? [], base + [n.n]) }
    }
}

struct ChatRow: View {
    var chat: ChatModel
    var dim = false

    var body: some View {
        HStack(spacing: 14) {
            AgentMark(kind: chat.agent, size: 20).opacity(dim ? 0.5 : 1)
            Text(chat.t).lineLimit(1).foregroundStyle(dim ? .secondary : .primary)
            Spacer(minLength: 8)
            switch chat.st {
            case .working: ProgressView()
            case .approval:
                HStack(spacing: 6) {
                    Circle().fill(Color.accentColor).frame(width: 8, height: 8)
                    Text("Needs you")
                }
                .font(.subheadline).foregroundStyle(Color.accentColor)
            case .queued: Text("Waiting").font(.subheadline).foregroundStyle(.secondary)
            default: Text(chat.tm).font(.subheadline).foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 4)
    }
}
