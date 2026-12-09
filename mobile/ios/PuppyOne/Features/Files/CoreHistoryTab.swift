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

/// The History tab: every saved version, newest first, by day.
struct CoreHistoryTab: View {
    @Environment(AppStore.self) private var store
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
                            HStack {
                                Text("Show Older Versions")
                                Spacer()
                                if loadingMore { ProgressView() }
                            }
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
        guard let files = store.backend.files else { return }
        loadingMore = more
        defer { loadingMore = false }
        do {
            list = try await files.versions(computerId: c.id, more: more)
            error = nil
        } catch {
            if !more { self.error = (error as? MobileError).map(\.text) ?? error.localizedDescription }
        }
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
    @Environment(AppStore.self) private var store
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
                                NavigationLink(value: Route.file(cid, pathComponents(f.path))) { ChangedRow(f: f) }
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
            guard let files = store.backend.files else { return }
            do { v = try await files.version(computerId: cid, versionId: id) }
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
