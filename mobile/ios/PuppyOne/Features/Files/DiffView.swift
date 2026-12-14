import SwiftUI

/// What a turn or a version changed in one file, as the chat board draws it (frame 6): the file's path and who
/// changed it, then the changes edge to edge (line numbers, added lines on green, removed on red), and
/// "Show in Files" at the bottom.
struct DiffView: View {
    @Environment(AppStore.self) private var store
    var cid: String
    var commit: String?
    var path: String
    @State private var width: CGFloat = 0

    var body: some View {
        let version = commit.flatMap { c in store.commits(cid).first { $0.id == c } }
        let change = (version?.files ?? store.changes(cid)).first { $0.path == path }
        let rows = NumberedDiffLine.number(store.diff(path: path, add: change?.add ?? 3, del: change?.del ?? 1))
        let name = path.split(separator: "/").last.map(String.init) ?? path
        ScrollView(.vertical) {
            VStack(alignment: .leading, spacing: 0) {
                VStack(alignment: .leading, spacing: 4) {
                    Text(path).foregroundStyle(PO.subtle).lineLimit(2).truncationMode(.middle)
                    HStack(spacing: 8) {
                        if let version {
                            if let agent = AgentKind(rawValue: version.a) {
                                AgentMark(kind: agent, size: 18)
                                Text("\(agent.name) · \(version.tm)")
                            } else {
                                Text(version.tm)
                            }
                            Text("·")
                        }
                        if let change {
                            Text("+\(change.add)").foregroundStyle(PO.ok)
                            if change.del > 0 { Text("−\(change.del)").foregroundStyle(PO.danger) }
                        }
                    }
                    .foregroundStyle(PO.subtle)
                    .monospacedDigit()
                }
                .font(PO.text)
                .padding(.horizontal, 20)

                ScrollView(.horizontal, showsIndicators: false) {
                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(rows) { DiffRow(row: $0) }
                    }
                    .frame(minWidth: width, alignment: .leading)
                    .padding(.vertical, 6)
                }
                .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
                .mask(LinearGradient(stops: [.init(color: .black, location: 0.9), .init(color: .clear, location: 1)],
                                     startPoint: .leading, endPoint: .trailing))
                .overlay(alignment: .top) { Rectangle().fill(PO.divider).frame(height: 1) }
                .overlay(alignment: .bottom) { Rectangle().fill(PO.divider).frame(height: 1) }
                .padding(.top, 18)
            }
            .padding(.top, 6)
        }
        .background(PO.canvas)
        .safeAreaInset(edge: .bottom) {
            Button { showInFiles() } label: {
                Label("Show in Files", systemImage: "folder").font(PO.label)
            }
            .buttonStyle(QuietButtonStyle(height: 50, radius: 12, wide: true))
            .padding(.horizontal, 20).padding(.bottom, 8)
        }
        .navigationTitle(name)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .principal) {
                HStack(spacing: 8) {
                    FileTile(kind: FileItem.kind(ext: (name as NSString).pathExtension.lowercased()), size: 20)
                    Text(name).font(.system(size: 16, weight: .semibold)).foregroundStyle(PO.ink).lineLimit(1)
                }
            }
            .sharedBackgroundVisibility(.hidden)
        }
    }

    private func showInFiles() {
        let folder = path.split(separator: "/").dropLast().map(String.init)
        if folder.isEmpty {
            store.navigator.computerTab[cid] = .files
            store.navigator.path.append(.computerDetails(cid))
        } else {
            store.navigator.path.append(.folder(cid, folder))
        }
    }
}

/// A diff line with the number it has in the file: the new number for kept and added lines, the old one for
/// removed lines, none for a hunk's header.
struct NumberedDiffLine: Identifiable, Hashable {
    var id: Int
    var line: DiffLine
    var number: Int?

    static func number(_ lines: [DiffLine]) -> [NumberedDiffLine] {
        var old = 1
        var new = 1
        return lines.enumerated().map { i, l in
            switch l.kind {
            case "@":
                if let (o, n) = starts(l.text) {
                    old = o
                    new = n
                }
                return NumberedDiffLine(id: i, line: l, number: nil)
            case "-":
                defer { old += 1 }
                return NumberedDiffLine(id: i, line: l, number: old)
            case "+":
                defer { new += 1 }
                return NumberedDiffLine(id: i, line: l, number: new)
            default:
                defer {
                    old += 1
                    new += 1
                }
                return NumberedDiffLine(id: i, line: l, number: new)
            }
        }
    }

    /// "@@ -84,7 +84,9 @@" → (84, 84).
    static func starts(_ header: String) -> (Int, Int)? {
        guard let o = header.firstMatch(of: /-(\d+)/), let n = header.firstMatch(of: /\+(\d+)/),
              let old = Int(o.1), let new = Int(n.1) else { return nil }
        return (old, new)
    }
}

private struct DiffRow: View {
    var row: NumberedDiffLine

    var body: some View {
        let kind = row.line.kind
        HStack(spacing: 0) {
            Text(row.number.map(String.init) ?? "").foregroundStyle(PO.subtle)
                .frame(width: 46, alignment: .trailing).padding(.trailing, 10)
            Text(kind == "+" ? "+" : kind == "-" ? "−" : "")
                .foregroundStyle(kind == "+" ? PO.ok : kind == "-" ? PO.danger : PO.subtle)
                .frame(width: 14, alignment: .leading)
            Text(row.line.text).foregroundStyle(kind == "@" ? PO.subtle : PO.ink)
                .fixedSize().padding(.trailing, 24)
        }
        .font(PO.monoSmall)
        .frame(maxWidth: .infinity, minHeight: 22, alignment: .leading)
        .background(fill(kind))
        .accessibilityElement(children: .combine)
    }

    private func fill(_ kind: String) -> Color {
        switch kind {
        case "+": PO.ok.opacity(0.13)
        case "-": PO.danger.opacity(0.11)
        case "@": PO.ink.opacity(0.03)
        default: .clear
        }
    }
}
