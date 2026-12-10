import SwiftUI

/// One turn: what you asked (a bubble on the right), how long the Agent worked (one line that opens into its
/// steps), and its answer. A time sits above the turn when it starts a new day or follows a long pause.
struct TurnView: View, Equatable {
    var turn: Turn
    var index: Int
    var live: Bool
    var agent: AgentKind
    var isCloud: Bool
    var computerId: String
    var computerName: String
    /// "Yesterday 21:04", or nil to show no time above this turn.
    var stamp: String?
    var expandedSteps: Set<String>
    var onToggleStep: (String) -> Void
    var onOpenDiff: (String, String?, String) -> Void

    nonisolated static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.turn == rhs.turn &&
        lhs.index == rhs.index &&
        lhs.live == rhs.live &&
        lhs.agent == rhs.agent &&
        lhs.isCloud == rhs.isCloud &&
        lhs.computerId == rhs.computerId &&
        lhs.computerName == rhs.computerName &&
        lhs.stamp == rhs.stamp &&
        lhs.expandedSteps == rhs.expandedSteps
    }

    /// The key in `expandedSteps` that opens this turn's steps.
    static func stepsKey(_ index: Int) -> String { "\(index):steps" }

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("TurnView#\(index)")
        #endif
        VStack(alignment: .leading, spacing: 0) {
            if let stamp {
                Text(stamp).font(.footnote).foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity).padding(.top, 22)
            }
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
                        .padding(.horizontal, 16).padding(.vertical, 11)
                        .background(RoundedRectangle(cornerRadius: 22, style: .continuous).fill(Color.accentColor.opacity(0.15)))
                        .textSelection(.enabled)
                }
            }
            .padding(.top, 18).padding(.bottom, 14)

            if turn.queued {
                Label("Waiting for \(computerName) to come back", systemImage: "clock").font(.footnote).foregroundStyle(.secondary)
            } else {
                let open = expandedSteps.contains(Self.stepsKey(index))
                if live || !turn.steps.isEmpty {
                    WorkLine(turn: turn, live: live, open: open) {
                        withAnimation(.snappy) { onToggleStep(Self.stepsKey(index)) }
                    }
                    if open {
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
                        .padding(.leading, 2)
                    }
                }
                if !turn.mdBlocks.isEmpty {
                    MarkdownView(blocks: turn.mdBlocks).padding(.top, 8)
                } else if !turn.a.isEmpty {
                    BlocksView(blocks: turn.a).padding(.top, 8)
                }
            }
        }
    }
}

/// "Worked for 15s ›": all of a turn's steps folded into one line; tap it to see them. While the Agent works
/// it counts up and names the step it is on.
private struct WorkLine: View {
    var turn: Turn
    var live: Bool
    var open: Bool
    var toggle: () -> Void

    var body: some View {
        Button(action: toggle) {
            HStack(spacing: 6) {
                if live, let start = turn.startedAt {
                    TimelineView(.periodic(from: .now, by: 1)) { ctx in
                        Text("Working for \(clock(ctx.date.timeIntervalSince(start)))").monospacedDigit()
                    }
                    if let now = turn.steps.last(where: { $0.live == true }) {
                        Text("· \(now.v) \(now.o)").foregroundStyle(.tertiary).lineLimit(1).truncationMode(.middle)
                    }
                } else if live {
                    Text("Thinking…")
                } else if let w = turn.worked {
                    Text("Worked for \(fmtSeconds(w))")
                } else {
                    Text(turn.steps.count == 1 ? "1 step" : "\(turn.steps.count) steps")
                }
                if !turn.steps.isEmpty {
                    Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(.tertiary)
                        .rotationEffect(.degrees(open ? 90 : 0))
                }
                Spacer(minLength: 0)
            }
            .font(.subheadline).foregroundStyle(.secondary)
            .frame(minHeight: 30)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(turn.steps.isEmpty)
        .accessibilityIdentifier("work-line")
        .accessibilityHint(open ? "Hide the steps" : "Show the steps")
    }
}

/// One step, opened from the work line. Thinking and commands open to show what they said; an edit opens its
/// diff. No timings: on a phone they are noise.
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
                    if step.live == true {
                        ProgressView().controlSize(.small)
                    } else if let m = step.m, step.k == .edit || step.failed == true {
                        // What an edit changed (+48 −6) or why a step failed; never how long it took.
                        Text(m).font(.footnote).foregroundStyle(step.failed == true ? Color.red : Color.secondary.opacity(0.7))
                    }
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
                    if step.k == .think {
                        Text(out).font(.footnote).foregroundStyle(.secondary).padding(.leading, 30)
                    } else {
                        ScrollView(.horizontal, showsIndicators: false) {
                            Text(out).font(.system(.caption, design: .monospaced)).padding(12)
                        }
                        .background(RoundedRectangle(cornerRadius: 12).fill(Color(.secondarySystemFill).opacity(0.6)))
                        .padding(.leading, 30)
                    }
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

extension Turn {
    /// The time shown above a turn: when the conversation starts, on a new day, or after an hour's pause.
    /// Today's turns show just the time; yesterday's say so; older ones carry their date.
    static func stamp(for date: Date?, after previous: Date?, now: Date = .now, calendar: Calendar = .current) -> String? {
        guard let date else { return nil }
        if let previous, calendar.isDate(date, inSameDayAs: previous), date.timeIntervalSince(previous) < 3600 {
            return nil
        }
        let time = date.formatted(date: .omitted, time: .shortened)
        if calendar.isDate(date, inSameDayAs: now) { return time }
        if let yesterday = calendar.date(byAdding: .day, value: -1, to: now), calendar.isDate(date, inSameDayAs: yesterday) {
            return String(localized: "Yesterday \(time)")
        }
        if calendar.isDate(date, equalTo: now, toGranularity: .year) {
            return date.formatted(.dateTime.month(.abbreviated).day().hour().minute())
        }
        return date.formatted(date: .abbreviated, time: .shortened)
    }
}
