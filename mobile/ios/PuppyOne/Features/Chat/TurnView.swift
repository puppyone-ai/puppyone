import SwiftUI
import UIKit

/// One turn: what you asked (in your own soft fill, on the right), one line for what the Agent did (open it to see
/// every step), and its answer, plain on the page. Live things sit only on the turn's last line: the running step's
/// ring, the dots while it writes, the amber dot while it waits for you. A time sits above a turn that starts a new
/// day or follows a long pause.
struct TurnView: View, Equatable {
    var turn: Turn
    var index: Int
    /// The Agent is working on this turn.
    var live: Bool
    /// The chat's newest turn: its answer carries Copy, Retry and Share underneath.
    var last: Bool
    /// It waits for you to allow something (the ask is docked over the composer).
    var waiting: Bool
    /// What the turn waits for before the Agent has it: the computer waking, then its Host.
    var reaching: Reaching?
    var agent: AgentKind
    var computerId: String
    var computerName: String
    /// "Yesterday 21:04", or nil to show no time above this turn.
    var stamp: String?
    var expandedSteps: Set<String>
    var onToggleStep: (String) -> Void
    var onOpenDiff: (String, String?, String) -> Void
    /// Asks the same thing again; nil when the chat can't send.
    var onRetry: (@MainActor () -> Void)?

    nonisolated static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.turn == rhs.turn && lhs.index == rhs.index && lhs.live == rhs.live && lhs.last == rhs.last &&
        lhs.waiting == rhs.waiting && lhs.reaching == rhs.reaching && lhs.agent == rhs.agent &&
        lhs.computerId == rhs.computerId && lhs.computerName == rhs.computerName && lhs.stamp == rhs.stamp &&
        lhs.expandedSteps == rhs.expandedSteps && (lhs.onRetry == nil) == (rhs.onRetry == nil)
    }

    /// The key in `expandedSteps` that opens a finished turn's steps.
    static func stepsKey(_ index: Int) -> String { "\(index):steps" }
    /// The key that closes a working turn's steps (they are open while it works, until the answer starts).
    static func closedKey(_ index: Int) -> String { "\(index):closed" }

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("TurnView#\(index)")
        #endif
        VStack(alignment: .leading, spacing: 0) {
            if let stamp {
                Text(stamp).font(PO.stamp).foregroundStyle(PO.subtle)
                    .frame(maxWidth: .infinity).padding(.top, 18).padding(.bottom, 4)
            }
            YourWords(turn: turn)
                .padding(.top, index > 0 && stamp == nil ? 28 : 10)
                .padding(.bottom, compactWork ? 5 : 14)
            if turn.queued {
                LiveNote(text: turn.status == "queued" ? "Waiting" : "Sends when \(computerName) is back") {
                    Image(systemName: "clock").font(.system(size: 14)).foregroundStyle(PO.subtle)
                }
            } else {
                work
                answer
                if !live {
                    ChangedFiles(steps: turn.steps, computerId: computerId, onOpenDiff: onOpenDiff)
                    if last && turn.hasAnswer && !waiting { AnswerActions(text: turn.copyText, retry: onRetry) }
                }
                if waiting {
                    LiveNote(text: "Waiting for you") { WaitingDot(size: 8) }
                }
            }
        }
    }

    private var compactWork: Bool {
        !live && !turn.queued && turn.hasAnswer && (turn.worked != nil || !turn.steps.isEmpty)
    }

    @ViewBuilder
    private var work: some View {
        let answering = turn.hasAnswer
        let showsSteps = live && !answering
        let open = showsSteps ? !expandedSteps.contains(Self.closedKey(index)) : expandedSteps.contains(Self.stepsKey(index))
        // While the computer wakes, the one line below says so with its own clock.
        if (live && reaching == nil) || turn.worked != nil || !turn.steps.isEmpty {
            WorkLine(turn: turn, live: live, open: open) {
                withAnimation(.snappy) { onToggleStep(showsSteps ? Self.closedKey(index) : Self.stepsKey(index)) }
            }
        }
        if open && !turn.steps.isEmpty {
            StepsList(steps: turn.steps, turnIndex: index, expanded: expandedSteps, computerId: computerId,
                      onToggle: onToggleStep, onOpenDiff: onOpenDiff)
        }
        // Before the first step: what is really happening, never a grey "Thinking".
        if live && turn.steps.isEmpty && !answering {
            switch reaching {
            case .waking: LiveNote(text: "Waking \(computerName)", since: turn.startedAt) { Ring(size: 13) }
            case .connecting: LiveNote(text: "Connecting to \(computerName)", since: turn.startedAt) { Ring(size: 13) }
            case nil: LiveNote(text: "Starting \(agent.name)") { Ring(size: 13) }
            }
        }
    }

    @ViewBuilder
    private var answer: some View {
        // The answer appears one finished paragraph at a time: while the Agent still writes, the paragraph it is
        // on stays back until the next one starts (or the turn ends).
        let blocks = live && turn.mdBlocks.count > 0 ? Array(turn.mdBlocks.dropLast()) : turn.mdBlocks
        Group {
            if !blocks.isEmpty {
                MarkdownView(blocks: blocks, selectable: false)
            } else if !turn.a.isEmpty {
                BlocksView(blocks: turn.a, selectable: false)
            }
        }
        .environment(\.chatAnswer, true)
        .padding(.top, compactWork && !expandedSteps.contains(Self.stepsKey(index)) ? 2 : 6)
        .padding(.bottom, 4)
        .contentShape(.contextMenuPreview, RoundedRectangle(cornerRadius: 16, style: .continuous).inset(by: -10))
        .contextMenu { if turn.hasAnswer && !live { AnswerMenu(text: turn.copyText, retry: onRetry) } }
        if live && turn.hasAnswer {
            WritingDots().padding(.bottom, 8)
        }
    }
}

/// What you asked: your own soft fill on the right. Long-press to copy it.
private struct YourWords: View {
    var turn: Turn

    var body: some View {
        HStack {
            Spacer(minLength: 56)
            VStack(alignment: .trailing, spacing: 6) {
                if !turn.attachments.isEmpty {
                    HStack {
                        ForEach(turn.attachments, id: \.self) {
                            Label($0, systemImage: "paperclip").font(PO.text).foregroundStyle(PO.muted)
                                .padding(.horizontal, 12).padding(.vertical, 6)
                                .background(Capsule().fill(PO.control))
                        }
                    }
                }
                Text(turn.u)
                    .font(PO.text).foregroundStyle(PO.ink).lineSpacing(3)
                    .padding(.horizontal, 15).padding(.vertical, 10)
                    .background(RoundedRectangle(cornerRadius: 20, style: .continuous).fill(PO.bubble))
                    .contentShape(.contextMenuPreview, RoundedRectangle(cornerRadius: 20, style: .continuous))
                    .contextMenu {
                        Button { UIPasteboard.general.string = turn.u } label: { Label("Copy", systemImage: "doc.on.doc") }
                    }
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("You: \(turn.u)")
    }
}

/// The last line of a turn while something is going on: a mark, then what it is.
private struct LiveNote<Mark: View>: View {
    var text: LocalizedStringKey
    /// Counts up from here (waking a computer takes a while; the clock shows it is still going).
    var since: Date? = nil
    @ViewBuilder var mark: Mark

    var body: some View {
        HStack(spacing: 10) {
            mark.frame(width: 20)
            Text(text).foregroundStyle(PO.muted)
            if let since {
                Text(since, style: .timer).foregroundStyle(PO.subtle).monospacedDigit()
            }
        }
        .font(PO.text)
        .frame(minHeight: 34)
    }
}

/// Under the newest answer: Copy, Retry, Share.
struct AnswerActions: View {
    var text: String
    var retry: (@MainActor () -> Void)?
    @State private var copied = false

    var body: some View {
        HStack(spacing: 2) {
            Button {
                UIPasteboard.general.string = text
                copied = true
                Task {
                    try? await Task.sleep(for: .seconds(1.5))
                    copied = false
                }
            } label: { icon(copied ? "checkmark" : "doc.on.doc") }
            .accessibilityLabel(copied ? "Copied" : "Copy")
            .sensoryFeedback(.success, trigger: copied) { _, now in now }
            if let retry {
                Button(action: retry) { icon("arrow.clockwise") }.accessibilityLabel("Retry")
            }
            ShareLink(item: text) { icon("square.and.arrow.up") }.accessibilityLabel("Share")
        }
        .buttonStyle(.plain)
        .foregroundStyle(PO.subtle)
        .padding(.leading, -9)
        .padding(.bottom, 6)
    }

    private func icon(_ name: String) -> some View {
        Image(systemName: name).font(.system(size: 16)).frame(width: 38, height: 38).contentShape(Rectangle())
    }
}

/// Long-press on an answer: Copy, Select Text, Retry, Share.
private struct AnswerMenu: View {
    var text: String
    var retry: (@MainActor () -> Void)?

    var body: some View {
        Button { UIPasteboard.general.string = text } label: { Label("Copy", systemImage: "doc.on.doc") }
        Button { SelectTextSheet.present(text) } label: { Label("Select Text", systemImage: "character.cursor.ibeam") }
        if let retry {
            Button(action: retry) { Label("Retry", systemImage: "arrow.clockwise") }
        }
        ShareLink(item: text) { Label("Share", systemImage: "square.and.arrow.up") }
    }
}

/// The answer as one block of selectable text, over the chat.
enum SelectTextSheet {
    @MainActor static func present(_ text: String) {
        let page = UIHostingController(rootView: SelectTextPage(text: text))
        page.sheetPresentationController?.detents = [.medium(), .large()]
        page.sheetPresentationController?.prefersGrabberVisible = true
        var top = HostApp.keyWindow?.rootViewController
        while let next = top?.presentedViewController { top = next }
        top?.present(page, animated: true)
    }
}

private struct SelectTextPage: View {
    var text: String
    var body: some View {
        ScrollView {
            Text(text).font(PO.text).foregroundStyle(PO.ink).lineSpacing(5).textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading).padding(24)
        }
        .background(PO.canvas)
    }
}

/// Three dots rising in turn while the Agent writes (still, with Reduce Motion).
struct WritingDots: View {
    @Environment(\.accessibilityReduceMotion) private var still

    var body: some View {
        TimelineView(.animation(paused: still)) { ctx in
            let t = ctx.date.timeIntervalSinceReferenceDate
            HStack(spacing: 4) {
                ForEach(0..<3) { i in
                    let phase = still ? 0 : sin((t / 1.2 - Double(i) * 0.125) * 2 * .pi)
                    Circle().fill(PO.subtle).frame(width: 5, height: 5)
                        .offset(y: phase > 0 ? -2.5 * phase : 0)
                        .opacity(0.45 + 0.55 * max(0, phase))
                }
            }
        }
        .frame(height: 20)
        .accessibilityLabel("Writing")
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
