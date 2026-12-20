import SwiftUI

struct FileConflict: View {
    let session: FileSession
    @State private var confirming = false
    @State private var copied = false
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    Text("The file changed on your computer. Your edits are still on this phone.")
                    if let remote = session.conflict {
                        let mine = session.source.components(separatedBy: "\n")
                        let theirs = remote.components(separatedBy: "\n")
                        let diff = Self.difference(mine, theirs)
                        version("On this iPhone", mine, diff.0, .green)
                        version("On the computer", theirs, diff.1, .orange)
                    }
                    Button(copied ? "Copied" : "Copy my edits") {
                        UIPasteboard.general.string = session.source
                        copied = true
                    }
                    Button("Discard my edits and load computer version", role: .destructive) { confirming = true }
                }
                .frame(maxWidth: .infinity, alignment: .leading).padding()
            }
            .navigationTitle("Compare changes")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { Button("Close") { dismiss() } }
            .confirmationDialog("Discard your changes?", isPresented: $confirming) {
                Button("Discard changes", role: .destructive) {
                    session.discard()
                    dismiss()
                }
            }
        }
    }

    /// Show the differing middle, with bounded context even on a large rewrite.
    private static func difference(_ a: [String], _ b: [String]) -> (Range<Int>, Range<Int>) {
        var first = 0
        let n = min(a.count, b.count)
        while first < n && a[first].utf8.elementsEqual(b[first].utf8) { first += 1 }
        var suffix = 0
        while suffix < n - first && a[a.count - suffix - 1].utf8.elementsEqual(b[b.count - suffix - 1].utf8) {
            suffix += 1
        }
        return (first..<(a.count - suffix), first..<(b.count - suffix))
    }

    private func version(_ title: LocalizedStringKey, _ lines: [String], _ changed: Range<Int>, _ color: Color) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title).font(.headline)
            if changed.isEmpty { Text("No lines here").font(.caption).foregroundStyle(.secondary) }
            LazyVStack(alignment: .leading, spacing: 2) {
                ForEach(max(0, changed.lowerBound - 2)..<min(lines.count, changed.upperBound + 2), id: \.self) { i in
                    Text(verbatim: "\(i + 1)  \(lines[i])").font(.footnote.monospaced()).textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(4).background(changed.contains(i) ? color.opacity(0.15) : .clear)
                }
            }
        }
    }
}
