import SwiftUI

/// The computers in the bar of a computer's page, as a wheel: the current one sits in a glass lens in the
/// middle, its neighbours slide in and out beside it as you page, fading towards the edges. Tap one to go there.
/// With `showsNew`, a plain plus for a new cloud computer follows the last one, as the pager's last page does.
struct ComputersCarousel: View {
    @Environment(AppStore.self) private var store
    /// The pager's position, in pages (fractional while you swipe).
    var pos: CGFloat
    var current: String
    var showsNew = false
    var select: (String) -> Void
    static let step: CGFloat = 46
    static let width: CGFloat = 232

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("ComputersCarousel")
        #endif
        let list = store.directory.computers
        ZStack {
            Capsule().fill(.clear)
                .frame(width: 56, height: 42)
                .glassEffect(.regular.interactive(), in: .capsule)
            ForEach(Array(list.enumerated()), id: \.element.id) { i, c in
                let d = CGFloat(i) - pos
                if abs(d) < 3 {
                    let a = min(abs(d), 1)
                    Button { select(c.id) } label: {
                        BigComputer(c, size: 32, face: .plain, badge: false)
                            .overlay(alignment: .topTrailing) {
                                if store.directory.presence[c.id]?.tone == .need {
                                    Circle().fill(PO.amber).frame(width: 8, height: 8)
                                        .background(Circle().fill(PO.canvas).padding(-1.5))
                                }
                            }
                            .frame(width: 44, height: 40)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .scaleEffect(1 - 0.2 * a)
                    .opacity(1 - 0.25 * a)
                    .offset(x: d * Self.step)
                    .accessibilityLabel(c.name)
                    .accessibilityAddTraits(c.id == current ? .isSelected : [])
                }
            }
            if showsNew {
                let d = CGFloat(list.count) - pos
                if abs(d) < 3 {
                    let a = min(abs(d), 1)
                    Button { select(ComputerPage.newPage) } label: {
                        PlusMark().frame(width: 44, height: 40).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .scaleEffect(1 - 0.2 * a)
                    .opacity(1 - 0.25 * a)
                    .offset(x: d * Self.step)
                    .accessibilityLabel("New Cloud Computer")
                    .accessibilityAddTraits(current == ComputerPage.newPage ? .isSelected : [])
                }
            }
        }
        .frame(width: Self.width, height: 44)
        .mask {
            LinearGradient(stops: [.init(color: .clear, location: 0), .init(color: .black, location: 0.2),
                                   .init(color: .black, location: 0.8), .init(color: .clear, location: 1)],
                           startPoint: .leading, endPoint: .trailing)
                .padding(.vertical, -10)
        }
    }
}

/// The place for a new computer in the bar: a plain plus, a little smaller and thinner than the computers.
struct PlusMark: View {
    var size: CGFloat = 18
    var weight: CGFloat = 1.6

    var body: some View {
        Path { p in
            let a = size * 0.14, m = size / 2
            p.move(to: CGPoint(x: m, y: a))
            p.addLine(to: CGPoint(x: m, y: size - a))
            p.move(to: CGPoint(x: a, y: m))
            p.addLine(to: CGPoint(x: size - a, y: m))
        }
        .stroke(PO.muted, style: StrokeStyle(lineWidth: weight, lineCap: .round))
        .frame(width: size, height: size)
    }
}
