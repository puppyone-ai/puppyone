import SwiftUI

/// One saved version on a computer's history.
struct TimelineEntry: Identifiable, Hashable {
    var id: String
    var day: String
    /// The Agent that saved it; nil for a person (who then wears their initial).
    var agent: AgentKind?
    var who: String
    var message: String
    /// "Claude Code · 9:38 · 3 files".
    var meta: String
    var route: Route?
}

/// A computer's history as one line down the left: Now at the top, then every version, newest first, each
/// with who saved it on the line. Tap one to see what it changed.
struct HistoryTimeline<Footer: View>: View {
    var entries: [TimelineEntry]
    @ViewBuilder var footer: Footer

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 14) {
                    Circle().fill(PO.ink).frame(width: 9, height: 9)
                        .background(Circle().fill(PO.canvas).padding(-4))
                        .frame(width: 20)
                    Text("Now").foregroundStyle(PO.muted)
                }
                .frame(height: 30)
                ForEach(days, id: \.self) { day in
                    Text(day).foregroundStyle(PO.subtle)
                        .padding(.leading, 34).padding(.top, 16).padding(.bottom, 4)
                    ForEach(entries.filter { $0.day == day }) { e in
                        if let route = e.route {
                            NavigationLink(value: route) { TimelineRow(e: e) }.buttonStyle(.plain)
                        } else {
                            TimelineRow(e: e)
                        }
                    }
                }
                footer.padding(.top, 16)
            }
            .font(PO.text)
            .background(alignment: .topLeading) {
                // The line, from Now to the last version.
                Rectangle().fill(PO.divider).frame(width: 1)
                    .padding(.top, 14).padding(.bottom, 24)
                    .offset(x: 9.5)
            }
            .padding(.horizontal, 20)
            .padding(.bottom, 40)
        }
        .scrollIndicators(.hidden)
    }

    private var days: [String] { entries.map(\.day).reduce(into: []) { if !$0.contains($1) { $0.append($1) } } }
}

private struct TimelineRow: View {
    var e: TimelineEntry
    var body: some View {
        HStack(alignment: .top, spacing: 14) {
            Group {
                if let agent = e.agent { AgentMark(kind: agent, size: 20, role: .navigation) } else { Avatar(name: e.who, size: 20) }
            }
            .background(Circle().fill(PO.canvas).padding(-4))
            .padding(.top, 1)
            VStack(alignment: .leading, spacing: 0) {
                Text(e.message).foregroundStyle(PO.ink).lineLimit(2)
                Text(e.meta).foregroundStyle(PO.subtle).lineLimit(1)
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 8)
        .contentShape(Rectangle())
    }
}
