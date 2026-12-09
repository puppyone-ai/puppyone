import SwiftUI

/// The dot (or moon, or spinner) and words that say what a computer is up to.
struct PresenceLine: View {
    var p: Presence
    var short = false

    var body: some View {
        HStack(spacing: 5) {
            switch p.tone {
            case .live: Circle().fill(Color.green).frame(width: 7, height: 7)
            case .need: Circle().fill(Color.accentColor).frame(width: 7, height: 7)
            case .asleep: Image(systemName: "moon.zzz.fill").imageScale(.small)
            case .boot: ProgressView().controlSize(.mini)
            case .off, .on: EmptyView()
            }
            Text(short ? p.short : p.text).lineLimit(1)
        }
        .foregroundStyle(p.tone == .need ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.secondary))
    }
}
