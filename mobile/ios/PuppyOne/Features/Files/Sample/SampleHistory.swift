import SwiftUI

/// A cloud computer's history in the sample: its commits on the timeline.
struct HistoryTab: View {
    @Environment(AppStore.self) private var store
    var c: Computer

    var body: some View {
        let all = store.commits(c.id)
        if all.isEmpty {
            Notice(title: "No versions yet", text: "Every time an Agent finishes, a version is saved here.")
        } else {
            HistoryTimeline(entries: all.map { k in
                let agent = AgentKind(rawValue: k.a)
                let who = agent?.name ?? String(localized: "You")
                let n = k.files.count
                return TimelineEntry(id: k.id, day: k.day, agent: agent, who: agent == nil ? store.user.name : who,
                                     message: k.msg, meta: "\(who) · \(k.tm) · \(n) file\(n == 1 ? "" : "s")",
                                     route: .commit(c.id, k.id))
            }) { EmptyView() }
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

struct ChangesTab: View {
    @Environment(AppStore.self) private var store
    var c: Computer
    var body: some View {
        let ch = store.changes(c.id)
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
        if let k = store.commits(cid).first(where: { $0.id == id }) {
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
                    if let chatId = k.chat, let ch = store.directory.chat(chatId) {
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
                Button("Go Back") {
                    store.restoreCommit(cid, commitId: id)
                    dismiss()
                }
            } message: { Text("This saves a new version that undoes it. Nothing is lost.") }
        }
    }
}
