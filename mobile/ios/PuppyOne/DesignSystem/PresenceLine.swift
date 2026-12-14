import SwiftUI

/// The words that say what a computer is up to: working (three rising dots after them), needs you (an amber
/// dot before them), asleep (a moon) or starting (a ring).
struct PresenceLine: View {
    var p: Presence
    var short = false

    var body: some View {
        HStack(spacing: 8) {
            switch p.tone {
            case .need: WaitingDot(size: 7).padding(.leading, -0.5)
            case .asleep: Image(systemName: "moon.zzz.fill").imageScale(.small)
            case .boot: Ring(size: 12, color: PO.muted)
            case .live, .off, .on: EmptyView()
            }
            Text(short ? p.short : p.text).lineLimit(1)
            if p.tone == .live { RisingDots().padding(.leading, -4) }
        }
        .foregroundStyle(PO.muted)
    }
}

/// Still working: three small dots rising one after another (still, with Reduce Motion).
struct RisingDots: View {
    @Environment(\.accessibilityReduceMotion) private var still

    var body: some View {
        TimelineView(.animation(paused: still)) { ctx in
            let t = ctx.date.timeIntervalSinceReferenceDate
            HStack(spacing: 3) {
                ForEach(0..<3, id: \.self) { i in
                    // 0–30 % of the beat up, 30–60 % down, then rest (the desktop's `rise`).
                    let phase = ((t - Double(i) * 0.15) / 1.2).truncatingRemainder(dividingBy: 1)
                    let k = still ? 0 : phase < 0.3 ? phase / 0.3 : phase < 0.6 ? (0.6 - phase) / 0.3 : 0
                    Circle().frame(width: 3, height: 3)
                        .offset(y: -3 * k)
                        .opacity(0.45 + 0.55 * k)
                }
            }
        }
        .frame(height: 8, alignment: .bottom)
        .accessibilityHidden(true)
    }
}
