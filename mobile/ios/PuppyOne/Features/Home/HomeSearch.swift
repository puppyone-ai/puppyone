import SwiftUI

/// Search the directory without waking computers or walking a remote workspace.
struct SearchResults: View {
    @Environment(AppStore.self) private var store
    var query: String

    var body: some View {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let chats = store.directory.allChats.filter { $0.t.localizedCaseInsensitiveContains(q) || $0.turns.contains { $0.u.localizedCaseInsensitiveContains(q) } }
        let computers = store.directory.matchingComputers(q)
        Section("Computers") {
            if computers.isEmpty { Text("No computers").foregroundStyle(.secondary) }
            ForEach(computers) { computer in
                Button { store.navigator.openComputer(computer.id) } label: {
                    HStack(spacing: 12) {
                        BigComputer(computer, size: 36)
                        Text(computer.name).foregroundStyle(PO.ink)
                    }
                }
                .accessibilityIdentifier("search-computer-\(computer.id)")
            }
        }
        Section("Chats") {
            if chats.isEmpty { Text("No chats").foregroundStyle(.secondary) }
            ForEach(chats) { ch in NavigationLink(value: Route.chat(ch.id)) { ChatRow(chat: ch) } }
        }
    }
}

extension ChatDirectory {
    func matchingComputers(_ query: String) -> [Computer] {
        computers.filter { $0.name.localizedCaseInsensitiveContains(query) }
    }
}

struct ChatRow: View {
    var chat: ChatModel
    var dim = false

    var body: some View {
        HStack(spacing: 14) {
            AgentMark(kind: chat.agent, size: 20, role: .navigation).opacity(dim ? 0.5 : 1)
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
