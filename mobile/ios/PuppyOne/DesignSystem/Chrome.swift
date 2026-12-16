import SwiftUI

// PuppyOne's own chrome primitives (v7): the thin strip that opens every computer tab, our minimal custom
// tab glyphs (one stroke, filled when chosen), and the Hall of Fame dot-grid stage. Pure drawing: no store.

/// The thin strip right under the bar on every computer tab: what this tab shows on the left, one quiet
/// action on the right. Every tab shares the same height and padding so switching tabs never jumps.
struct TabStrip<Leading: View, Trailing: View>: View {
    @ViewBuilder var leading: Leading
    @ViewBuilder var trailing: Trailing

    var body: some View {
        HStack(alignment: .center, spacing: 8) {
            leading
            Spacer(minLength: 8)
            trailing.fixedSize(horizontal: true, vertical: false)
        }
        .font(PO.note)
        .frame(minHeight: 36)
        .padding(.horizontal, 22)
        .padding(.top, 10)
        .padding(.bottom, 6)
    }
}

/// PuppyOne's minimal tab glyphs: one stroke weight, one corner feel; outline at rest, filled when chosen.
enum TabGlyphKind {
    case chats
    case files
    case screen
}

struct TabGlyph: View {
    var kind: TabGlyphKind
    var selected: Bool
    var size: CGFloat = 22

    var body: some View {
        Canvas { ctx, sz in
            let k = min(sz.width, sz.height) / 24
            let style = StrokeStyle(lineWidth: 1.7 * k, lineCap: .round, lineJoin: .round)
            let color: Color = selected ? PO.ink : PO.subtle
            switch kind {
            case .chats:
                let p = Self.chatPath(k: k)
                if selected { ctx.fill(p, with: .color(color)) }
                ctx.stroke(p, with: .color(color), style: style)
            case .files:
                let p = Self.folderPath(k: k)
                if selected { ctx.fill(p, with: .color(color)) }
                ctx.stroke(p, with: .color(color), style: style)
            case .screen:
                let screen = Path(roundedRect: CGRect(x: 3 * k, y: 4.5 * k, width: 18 * k, height: 12 * k),
                                  cornerRadius: 2.6 * k, style: .continuous)
                if selected { ctx.fill(screen, with: .color(color)) }
                ctx.stroke(screen, with: .color(color), style: style)
                var base = Path()
                base.move(to: CGPoint(x: 8.5 * k, y: 20 * k))
                base.addLine(to: CGPoint(x: 15.5 * k, y: 20 * k))
                let baseStyle = StrokeStyle(lineWidth: (selected ? 1.9 : 1.7) * k, lineCap: .round, lineJoin: .round)
                ctx.stroke(base, with: .color(color), style: baseStyle)
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }

    private static func chatPath(k: CGFloat) -> Path {
        Path { p in
            p.move(to: CGPoint(x: 6 * k, y: 5 * k))
            p.addArc(tangent1End: CGPoint(x: 21 * k, y: 5 * k), tangent2End: CGPoint(x: 21 * k, y: 17 * k), radius: 3 * k)
            p.addArc(tangent1End: CGPoint(x: 21 * k, y: 17 * k), tangent2End: CGPoint(x: 11.8 * k, y: 17 * k), radius: 3 * k)
            p.addLine(to: CGPoint(x: 11.8 * k, y: 17 * k))
            p.addLine(to: CGPoint(x: 7.5 * k, y: 20.2 * k))
            p.addLine(to: CGPoint(x: 7.5 * k, y: 17 * k))
            p.addArc(tangent1End: CGPoint(x: 3 * k, y: 17 * k), tangent2End: CGPoint(x: 3 * k, y: 5 * k), radius: 3 * k)
            p.addArc(tangent1End: CGPoint(x: 3 * k, y: 5 * k), tangent2End: CGPoint(x: 6 * k, y: 5 * k), radius: 3 * k)
            p.closeSubpath()
        }
    }

    private static func folderPath(k: CGFloat) -> Path {
        Path { p in
            p.move(to: CGPoint(x: 6 * k, y: 5.5 * k))
            p.addLine(to: CGPoint(x: 9.6 * k, y: 5.5 * k))
            p.addLine(to: CGPoint(x: 11.6 * k, y: 7.5 * k))
            p.addArc(tangent1End: CGPoint(x: 20.5 * k, y: 7.5 * k), tangent2End: CGPoint(x: 20.5 * k, y: 19.5 * k), radius: 2.5 * k)
            p.addArc(tangent1End: CGPoint(x: 20.5 * k, y: 19.5 * k), tangent2End: CGPoint(x: 3.5 * k, y: 19.5 * k), radius: 2.5 * k)
            p.addArc(tangent1End: CGPoint(x: 3.5 * k, y: 19.5 * k), tangent2End: CGPoint(x: 3.5 * k, y: 5.5 * k), radius: 2.5 * k)
            p.addArc(tangent1End: CGPoint(x: 3.5 * k, y: 5.5 * k), tangent2End: CGPoint(x: 6 * k, y: 5.5 * k), radius: 2.5 * k)
            p.closeSubpath()
        }
    }
}

/// A fine dot grid under the Hall of Fame stand, fading out from the middle.
struct HallDotGrid: View {
    static let tick = Color(light: (0x2D2B26, 0.22), dark: (0xFFF4E1, 0.2))

    var body: some View {
        Canvas { ctx, size in
            let step: CGFloat = 14
            var y: CGFloat = 7
            while y < size.height {
                var x: CGFloat = 7
                while x < size.width {
                    ctx.fill(Path(ellipseIn: CGRect(x: x - 0.9, y: y - 0.9, width: 1.8, height: 1.8)), with: .color(Self.tick))
                    x += step
                }
                y += step
            }
        }
        .mask {
            GeometryReader { g in
                RadialGradient(stops: [.init(color: .black, location: 0.25), .init(color: .clear, location: 1)],
                               center: UnitPoint(x: 0.5, y: 0.62), startRadius: 0, endRadius: g.size.width * 0.62)
                    .scaleEffect(x: 1, y: 0.58 * g.size.height / (0.62 * g.size.width), anchor: UnitPoint(x: 0.5, y: 0.62))
            }
        }
        .opacity(0.65)
        .allowsHitTesting(false)
    }
}

/// The Hall of Fame stage for an empty computer: fading dot grid behind it, a dashed oval floor beneath it.
struct StageBackdrop<Content: View>: View {
    @ViewBuilder var content: Content

    var body: some View {
        ZStack(alignment: .bottom) {
            HallDotGrid().padding(.horizontal, 10).padding(.bottom, 16)
            Ellipse()
                .stroke(PO.ink.opacity(0.24), style: StrokeStyle(lineWidth: 1, dash: [4, 4]))
                .frame(width: 220, height: 34)
                .offset(y: 10)
            content
        }
        .frame(width: 300, height: 170, alignment: .bottom)
    }
}

/// A panel with a 1 pt edge; with `depth`, the next cards peek out under it.
struct StackedCard<Content: View>: View {
    var depth = 0
    @ViewBuilder var content: Content

    var body: some View {
        content
            .padding(.horizontal, 14).padding(.vertical, 12)
            .frame(minHeight: 76)
            .background(panel(0))
            .background(alignment: .bottom) {
                ZStack(alignment: .bottom) {
                    if depth > 1 { panel(2).padding(.horizontal, 20).frame(height: 30).offset(y: 15) }
                    if depth > 0 { panel(1).padding(.horizontal, 10).frame(height: 30).offset(y: 8) }
                }
            }
            .padding(.bottom, depth > 1 ? 15 : depth > 0 ? 8 : 0)
    }

    private func panel(_ level: Int) -> some View {
        RoundedRectangle(cornerRadius: 24, style: .continuous).fill(PO.surface)
            .overlay(RoundedRectangle(cornerRadius: 24, style: .continuous).strokeBorder(PO.edge, lineWidth: 1))
            .brightness(level == 0 ? 0 : level == 1 ? -0.04 : -0.08)
    }
}

/// The place for a new computer: a plain plus, thinner than the computers beside it.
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
