import SwiftUI

/// The glyphs and hit targets stay put. Only the glass behind the selection travels.
struct ComputerTabBar: View {
    private static let hitHeight: CGFloat = 44
    private static let top: CGFloat = 4
    static let height = hitHeight + top

    var tabs: [ComputerTab]
    var selection: ComputerTab
    var select: (ComputerTab) -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.accessibilityReduceTransparency) private var opaque
    @Environment(\.layoutDirection) private var direction

    private let width: CGFloat = 64
    private let gap: CGFloat = 24

    var body: some View {
        HStack(spacing: gap) {
            ForEach(tabs, id: \.self) { tab in
                let on = tab == selection
                Button { select(tab) } label: {
                    TabGlyph(kind: tab.glyph, selected: on, size: 22)
                        .frame(width: width, height: Self.hitHeight)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(tab.title)
                .accessibilityIdentifier("tab-\(tab.rawValue)")
                .accessibilityAddTraits(on ? .isSelected : [])
                .accessibilityShowsLargeContentViewer { Label(tab.title, systemImage: tab.symbol) }
            }
        }
        .background(alignment: .leading) {
            if let index = tabs.firstIndex(of: selection) {
                let offset = CGFloat(index) * (width + gap)
                highlight
                    .frame(width: width, height: 32)
                    .offset(x: direction == .rightToLeft ? -offset : offset)
                    .animation(reduceMotion ? nil : .spring(duration: 0.34, bounce: 0.16), value: index)
                    .allowsHitTesting(false)
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.top, Self.top)
    }

    @ViewBuilder private var highlight: some View {
        if opaque {
            Capsule().fill(PO.selected)
        } else {
            Color.clear.glassEffect(.regular.tint(PO.ink.opacity(0.08)), in: .capsule)
        }
    }
}
