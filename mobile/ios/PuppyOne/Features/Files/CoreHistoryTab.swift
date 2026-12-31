import SwiftUI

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

/// A cloud computer's history through the core: every saved version, newest first, on the timeline.
struct CoreHistoryTab: View {
    @Environment(AppStore.self) private var store
    var c: Computer
    @State private var page = PageRead<MachineTarget, VersionList>()

    var body: some View {
        Group {
            if page.key == c.target, let list = page.value {
                if list.versions.isEmpty {
                    Notice(title: "No versions yet", text: "Every time an Agent finishes, a version is saved here.")
                } else {
                    HistoryTimeline(entries: list.versions.map { v in
                        TimelineEntry(id: v.id, day: v.day, agent: v.agent, who: v.who,
                                      message: v.message.isEmpty ? String(localized: "Saved") : v.message,
                                      meta: v.time.isEmpty ? v.who : "\(v.who) · \(v.time)", route: .commit(c.id, v.id))
                    }) {
                        if list.hasMore {
                            if let problem = page.problem { Text(problem).foregroundStyle(.secondary) }
                            Button { store.loadVersions(page, on: c, more: true) } label: {
                                HStack(spacing: 10) {
                                    if page.loading { Ring() }
                                    Text("Show Older Versions")
                                }
                            }
                            .buttonStyle(QuietButtonStyle())
                            .disabled(page.loading)
                            .padding(.leading, 34)
                        }
                    }
                }
            } else if let error = page.problem {
                Notice(title: "Couldn’t read versions", text: error, retry: { store.loadVersions(page, on: c) })
            } else {
                Ring().frame(maxWidth: .infinity).padding(.top, 160)
            }
        }
        .onChange(of: c.target, initial: true) { _, _ in store.loadVersions(page, on: c) }
        .onDisappear { page.clear() }
    }
}

/// One saved version: who saved it and which files it changed.
struct CoreVersionView: View {
    @Environment(AppStore.self) private var store
    var cid: String
    var id: String
    @State private var page = PageRead<AppStore.VersionKey, VersionInfo>()

    var body: some View {
        let selection = store.directory.computer(cid)?.target.map { AppStore.VersionKey(target: $0, id: id) }
        Group {
            if page.key == selection, let v = page.value {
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
                                NavigationLink(value: Route.file(cid, pathComponents(f.path))) { ChangedRow(f: f) }
                            }
                        }
                    }
                }
                .navigationTitle(v.time)
            } else if let error = page.problem {
                ContentUnavailableView("Couldn’t Read This Version", systemImage: "exclamationmark.triangle", description: Text(error))
            } else {
                ProgressView()
            }
        }
        .navigationBarTitleDisplayMode(.inline)
        .onChange(of: selection, initial: true) { _, next in store.loadVersion(page, for: next) }
        .onDisappear { page.clear() }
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
