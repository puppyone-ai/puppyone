import SwiftUI

struct TurnView: View, Equatable {
    var turn: Turn
    var index: Int
    var live: Bool
    var agent: AgentKind
    var isCloud: Bool
    var computerId: String
    var computerName: String
    var expandedSteps: Set<String>
    var onToggleStep: (String) -> Void
    var onOpenDiff: (String, String?, String) -> Void
    var showTimeline: () -> Void

    nonisolated static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.turn == rhs.turn &&
        lhs.index == rhs.index &&
        lhs.live == rhs.live &&
        lhs.agent == rhs.agent &&
        lhs.isCloud == rhs.isCloud &&
        lhs.computerId == rhs.computerId &&
        lhs.computerName == rhs.computerName &&
        lhs.expandedSteps == rhs.expandedSteps
    }

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("TurnView#\(index)")
        #endif
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Spacer(minLength: 60)
                VStack(alignment: .trailing, spacing: 6) {
                    if !turn.attachments.isEmpty {
                        HStack {
                            ForEach(turn.attachments, id: \.self) {
                                Label($0, systemImage: "paperclip").font(.footnote)
                                    .padding(.horizontal, 10).padding(.vertical, 6)
                                    .background(Capsule().fill(Color(.secondarySystemFill)))
                            }
                        }
                    }
                    Text(turn.u)
                        .padding(.horizontal, 14).padding(.vertical, 10)
                        .background(RoundedRectangle(cornerRadius: 20, style: .continuous).fill(Color(.systemGray5)))
                        .textSelection(.enabled)
                }
            }
            .padding(.top, 20).padding(.bottom, 16)

            if turn.queued {
                Label("Waiting for \(computerName) to come back", systemImage: "clock").font(.footnote).foregroundStyle(.secondary)
            } else {
                Button(action: showTimeline) {
                    HStack(spacing: 10) {
                        if live, let start = turn.startedAt {
                            TimelineView(.periodic(from: .now, by: 1)) { ctx in
                                Text("Working for \(clock(ctx.date.timeIntervalSince(start)))").monospacedDigit()
                            }
                        } else if let w = turn.worked {
                            Text("Worked for \(fmtSeconds(w))")
                        } else {
                            Text("Thinking…")
                        }
                        Ribbon(spans: turn.tl, live: live)
                        Spacer()
                        Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(.tertiary)
                    }
                    .font(.footnote).foregroundStyle(.secondary)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .padding(.bottom, 6)

                ForEach(Array(turn.steps.enumerated()), id: \.element.id) { si, step in
                    let key = "\(index):\(si)"
                    StepRow(
                        step: step,
                        isOpen: expandedSteps.contains(key),
                        computerId: computerId,
                        onToggle: { onToggleStep(key) },
                        onOpenDiff: onOpenDiff
                    )
                }
                if !turn.mdBlocks.isEmpty {
                    MarkdownView(blocks: turn.mdBlocks).padding(.top, 10)
                } else if !turn.a.isEmpty {
                    BlocksView(blocks: turn.a).padding(.top, 10)
                }
            }
        }
    }
}

private struct StepRow: View {
    var step: Step
    var isOpen: Bool
    var computerId: String
    var onToggle: () -> Void
    var onOpenDiff: (String, String?, String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Button {
                if step.k == .edit, let d = step.diff, d.count == 3, let path = d[2] {
                    onOpenDiff(d[0] ?? computerId, d[1], path)
                } else if step.out != nil || step.list != nil {
                    withAnimation(.snappy) { onToggle() }
                }
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: symbol).font(.subheadline).foregroundStyle(.secondary).frame(width: 20)
                    Text(step.v)
                    Text(step.o).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 6)
                    if step.live == true { ProgressView().controlSize(.small) }
                    else if let m = step.m { Text(m).font(.footnote).foregroundStyle(step.failed == true ? Color.red : Color.secondary.opacity(0.7)) }
                }
                .font(.subheadline)
                .frame(minHeight: 32)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            if isOpen {
                if let list = step.list {
                    VStack(alignment: .leading, spacing: 4) { ForEach(list, id: \.self) { Text($0) } }
                        .font(.footnote).foregroundStyle(.secondary).padding(.leading, 30)
                }
                if let out = step.out {
                    ScrollView(.horizontal, showsIndicators: false) {
                        Text(out).font(.system(.caption, design: .monospaced)).padding(12)
                    }
                    .background(RoundedRectangle(cornerRadius: 12).fill(Color(.secondarySystemFill).opacity(0.6)))
                    .padding(.leading, 30)
                }
            }
        }
    }

    private var symbol: String {
        switch step.k {
        case .explore: "safari"
        case .run: "apple.terminal"
        case .edit: "pencil"
        case .think: "brain"
        }
    }
}
