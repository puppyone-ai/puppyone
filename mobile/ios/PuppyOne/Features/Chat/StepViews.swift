import SwiftUI

// What the Agent did in a turn, as the chat board draws it (artifact/ade-mobile/computer-page-own-style/chat-v1):
// one line for the turn with its clock, one line per step under it (a glyph, a human verb, what it acted on, how
// it went), a command's output on the control fill, and the files it changed after the answer.

/// The turn's one line: its clock, and the steps folded behind it. Nothing on it moves but the clock.
struct WorkLine: View {
    var turn: Turn
    var live: Bool
    var open: Bool
    var toggle: () -> Void

    var body: some View {
        Button(action: toggle) {
            HStack(spacing: 6) {
                if live, let start = turn.startedAt {
                    TimelineView(.periodic(from: .now, by: 1)) { ctx in
                        Text("Working for \(clock(max(0, ctx.date.timeIntervalSince(start))))").monospacedDigit()
                    }
                } else if live {
                    Text("Working")
                } else if let w = turn.worked {
                    Text("Worked for \(turnTime(w))").monospacedDigit()
                } else {
                    Text(turn.steps.count == 1 ? "1 step" : "\(turn.steps.count) steps")
                }
                if !turn.steps.isEmpty {
                    Image(systemName: open ? "chevron.down" : "chevron.right")
                        .font(.system(size: 11, weight: .semibold)).foregroundStyle(PO.subtle)
                }
                Spacer(minLength: 0)
            }
            .font(live ? PO.text : PO.note).foregroundStyle(PO.muted)
            .frame(minHeight: 32)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(turn.steps.isEmpty)
        .accessibilityIdentifier("work-line")
        .accessibilityHint(open ? "Hide the steps" : "Show the steps")
    }
}

/// Every step of a turn. A failed command shows its output until you close it; the running one shows its tail.
struct StepsList: View {
    var steps: [Step]
    var turnIndex: Int
    var expanded: Set<String>
    var computerId: String
    var onToggle: (String) -> Void
    var onOpenDiff: (String, String?, String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(steps.enumerated()), id: \.element.id) { si, step in
                let key = "\(turnIndex):\(si)"
                // A failure is open unless closed; everything else is closed unless opened.
                let open = step.failed == true ? !expanded.contains(key + ":x") : expanded.contains(key)
                StepRow(step: step) {
                    if step.k == .edit, let d = step.diff, d.count == 3, let path = d[2] {
                        onOpenDiff(d[0] ?? computerId, d[1], path)
                    } else if step.out != nil || step.list != nil {
                        withAnimation(.snappy) { onToggle(step.failed == true ? key + ":x" : key) }
                    }
                }
                if step.live == true, let out = step.out, !out.isEmpty {
                    OutputCard(text: out, tail: true)
                } else if open {
                    if let list = step.list {
                        VStack(alignment: .leading, spacing: 4) { ForEach(list, id: \.self) { Text($0) } }
                            .font(PO.text).foregroundStyle(PO.subtle).padding(.leading, 30).padding(.bottom, 6)
                    }
                    if let out = step.out {
                        if step.k == .think {
                            Text(out).font(PO.text).foregroundStyle(PO.muted).padding(.leading, 30).padding(.bottom, 6)
                        } else {
                            OutputCard(text: out, failed: step.failed == true, meta: step.failed == true ? nil : step.m)
                        }
                    }
                }
            }
        }
        .padding(.bottom, 6)
    }
}

/// One step: glyph, verb, object, and on the right how it went (✓ and its time, what an edit changed, failed).
struct StepRow: View {
    var step: Step
    var tap: () -> Void

    var body: some View {
        let failed = step.failed == true
        Button(action: tap) {
            HStack(spacing: 10) {
                Group {
                    if step.live == true { Ring(size: 13) } else { Image(systemName: glyph).font(.system(size: 15)) }
                }
                .foregroundStyle(failed ? PO.danger : PO.subtle)
                .frame(width: 20)
                Text(step.v).foregroundStyle(PO.muted).fixedSize()
                Text(step.o)
                    .font(step.k == .run ? PO.mono : PO.text)
                    .foregroundStyle(PO.ink)
                    .lineLimit(1).truncationMode(.tail)
                Spacer(minLength: 10)
                meta(failed: failed)
            }
            .font(PO.text)
            .frame(minHeight: 34)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private func meta(failed: Bool) -> some View {
        if failed {
            Text("failed").foregroundStyle(PO.danger).fixedSize()
        } else if step.live == true || step.k == .think {
            EmptyView()
        } else if step.k == .edit {
            if let counts = DiffCounts(step.m) { counts }
        } else if step.k == .run, let m = step.m {
            HStack(spacing: 5) {
                Image(systemName: "checkmark").font(.system(size: 11, weight: .semibold)).foregroundStyle(PO.ok)
                Text(m).foregroundStyle(PO.subtle).monospacedDigit()
            }
            .fixedSize()
        }
    }

    private var glyph: String {
        switch step.k {
        case .explore: step.v.hasPrefix("Read") ? "doc.text" : "magnifyingglass"
        case .run: "apple.terminal"
        case .edit: "pencil"
        case .think: "lightbulb"
        }
    }
}

/// What an edit changed, "+48 −6", in green and red. Nil when the step doesn't say (the core gives no counts).
struct DiffCounts: View {
    var add: Int
    var del: Int?

    init?(_ m: String?) {
        guard let m, let plus = m.range(of: #"\+(\d+)"#, options: .regularExpression),
              let a = Int(m[plus].dropFirst()) else { return nil }
        add = a
        if let minus = m.range(of: #"[−-](\d+)"#, options: .regularExpression) {
            del = Int(m[minus].dropFirst())
        }
    }

    var body: some View {
        HStack(spacing: 6) {
            Text("+\(add)").foregroundStyle(PO.ok)
            if let del, del > 0 { Text("−\(del)").foregroundStyle(PO.danger) }
        }
        .monospacedDigit()
        .fixedSize()
    }
}

/// A command's output on the control fill. Long output shows its first lines and "Show All"; a running
/// command shows only its last few lines, fading in from the top.
struct OutputCard: View {
    var text: String
    var tail = false
    var failed = false
    var meta: String?
    @State private var all = false

    private static let shown = 8

    var body: some View {
        let lines = text.split(separator: "\n", omittingEmptySubsequences: false)
        let cut = !all && !tail && lines.count > Self.shown
        let body = tail ? lines.suffix(3).joined(separator: "\n")
            : cut ? lines.prefix(Self.shown).joined(separator: "\n") : text
        VStack(alignment: .leading, spacing: 8) {
            ScrollView(.horizontal, showsIndicators: false) {
                Text(body).font(PO.monoSmall).foregroundStyle(failed ? PO.danger : PO.ink)
                    .lineSpacing(2.5).fixedSize()
            }
            .mask(LinearGradient(stops: [.init(color: .black, location: 0.88), .init(color: .clear, location: 1)],
                                 startPoint: .leading, endPoint: .trailing))
            if cut || meta != nil {
                HStack(spacing: 8) {
                    if let meta { Text(meta).foregroundStyle(PO.subtle).monospacedDigit() }
                    Spacer(minLength: 0)
                    if cut {
                        Button("Show All \(lines.count) Lines") { withAnimation(.snappy) { all = true } }
                            .foregroundStyle(PO.muted)
                    }
                }
                .font(.system(size: 13))
            }
        }
        .padding(.horizontal, 12).padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(PO.control))
        .mask(tail ? AnyView(LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .init(x: 0.5, y: 0.4)))
                   : AnyView(Color.black))
        .padding(.leading, 30).padding(.top, 2).padding(.bottom, 8)
    }
}

/// The files a turn changed, after its answer: desktop's file tiles in flat rows. Tap one to see its changes.
struct ChangedFiles: View {
    var steps: [Step]
    var computerId: String
    var onOpenDiff: (String, String?, String) -> Void

    var body: some View {
        let edits = Self.files(steps)
        if !edits.isEmpty {
            VStack(alignment: .leading, spacing: 0) {
                Text(edits.count == 1 ? "Changed 1 file" : "Changed \(edits.count) files")
                    .font(PO.text).foregroundStyle(PO.muted).frame(height: 28)
                ForEach(edits, id: \.id) { step in
                    let name = String(step.o.split(separator: "/").last ?? Substring(step.o))
                    Button {
                        if let d = step.diff, d.count == 3, let path = d[2] { onOpenDiff(d[0] ?? computerId, d[1], path) }
                    } label: {
                        HStack(spacing: 12) {
                            FileTile(kind: FileItem.kind(ext: (name as NSString).pathExtension.lowercased()), size: 26)
                            Text(name).foregroundStyle(PO.ink).lineLimit(1)
                            Spacer(minLength: 8)
                            if let counts = DiffCounts(step.m) { counts }
                        }
                        .font(PO.text)
                        .frame(height: 44)
                        .padding(.horizontal, 8)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(FlatRowStyle())
                    .padding(.horizontal, -16)
                    .disabled(step.diff == nil)
                }
            }
            .padding(.top, 6)
            .padding(.bottom, 4)
        }
    }

    /// One row per file, the last edit of each.
    static func files(_ steps: [Step]) -> [Step] {
        var seen = Set<String>()
        return Array(steps.reversed().filter { $0.k == .edit && !$0.o.isEmpty && seen.insert($0.o).inserted }.reversed())
    }
}
