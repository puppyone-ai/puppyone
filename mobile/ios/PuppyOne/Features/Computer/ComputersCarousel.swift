import SwiftUI

/// The computers in the bar of a computer's page, as a wheel: the current one sits in a glass lens in the
/// middle, its neighbours slide in and out beside it as you page, fading towards the edges. Tap one to go there.
/// With `showsNew`, an empty place for a new cloud computer follows the last one, as the pager's last page does.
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
                                    Circle().fill(Color.accentColor).frame(width: 8, height: 8)
                                        .overlay(Circle().strokeBorder(.white, lineWidth: 1.5).padding(-1.5))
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
                        NewComputerSlot(size: 32).frame(width: 44, height: 40).contentShape(Rectangle())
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
