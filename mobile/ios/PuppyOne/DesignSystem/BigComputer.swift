import SwiftUI

// The computer as an object: its Hall-of-Fame body in its colour, and in the screen cut-out what is on its
// screen (a cloud computer's real picture) or what its Agent is doing (your own computers don't send theirs).

/// A computer, big: body, highlight, the floor under it, and a real screen.
struct BigComputer: View {
    @Environment(AppStore.self) private var store
    var c: Computer
    var size: CGFloat
    var face: Face = .auto
    var badge = true

    enum Face {
        /// What we have without opening anything: the last picture seen, or what the Agent is doing.
        /// Never opens a screen: opening one wakes a sleeping computer.
        case auto
        /// Just the dark glass (tiny marks in the bar).
        case plain
    }

    init(_ c: Computer, size: CGFloat, face: Face = .auto, badge: Bool = true) {
        self.c = c
        self.size = size
        self.face = face
        self.badge = badge
    }

    /// Corner radius of each shape's screen, and where its feet touch the floor (24-unit box).
    static let screenRadius: [String: CGFloat] = ["macbook": 1, "thinkpad": 0.5, "apple2": 0.9, "lisa": 0.8, "mac1984": 1.4,
                                                  "imacg3": 1.4, "imacg4": 0.8, "alto": 0.6]
    static let foot: [String: CGFloat] = ["macbook": 19.6, "thinkpad": 19.6, "apple2": 21.8, "lisa": 21.6, "mac1984": 22.4,
                                          "imacg3": 22, "imacg4": 22.2, "alto": 21.8,
                                          "nextcube": 22, "macpro13": 22.1, "spectrum": 17.5, "cray1": 22.4]

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("BigComputer")
        #endif
        let k = size / 24
        let s = store.shape(c.shape)?.screen
        // Computers without a screen of their own (Cube, Mac Pro, Spectrum, Cray) are drawn just as they are.
        let scr: CGRect? = s.flatMap { $0.count >= 4 ? CGRect(x: $0[0], y: $0[1], width: $0[2], height: $0[3]) : nil }
        let radius = (Self.screenRadius[c.shape] ?? 0.8) * k
        let foot = (Self.foot[c.shape] ?? 21.6) * k
        let p = store.directory.presence[c.id] ?? .empty
        ZStack(alignment: .topLeading) {
            Ellipse()
                .fill(EllipticalGradient(colors: [.black.opacity(0.17), .black.opacity(0)], center: .center, startRadiusFraction: 0, endRadiusFraction: 0.5))
                .frame(width: size * 0.84, height: size * 0.11)
                .offset(x: size * 0.08, y: foot - size * 0.055)
            Shell(shape: c.shape, color: Color(hex: c.color))
            if let scr {
                ScreenFace(c: c, face: face, presence: p)
                    .frame(width: scr.width * k, height: scr.height * k)
                    .overlay {
                        LinearGradient(stops: [.init(color: .white.opacity(0.2), location: 0), .init(color: .white.opacity(0), location: 0.4)],
                                       startPoint: .topLeading, endPoint: .bottomTrailing)
                    }
                    .clipShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
                    .offset(x: scr.minX * k, y: scr.minY * k)
            } else {
                Image("mark-\(c.shape)-white").resizable().renderingMode(.template).foregroundStyle(.white.opacity(0.95))
            }
            if badge && p.tone == .need {
                let d = max(8, size / 16)
                let at = scr.map { CGPoint(x: $0.maxX, y: $0.minY) } ?? CGPoint(x: 20, y: 3)
                Circle().fill(Color.accentColor).frame(width: d, height: d)
                    .overlay(Circle().strokeBorder(.white, lineWidth: max(1.5, d / 5)).padding(-max(1.5, d / 5)))
                    .offset(x: at.x * k - d / 2, y: at.y * k - d / 2)
            }
        }
        .frame(width: size, height: size, alignment: .topLeading)
        .saturation(c.status == .offline ? 0.25 : c.status == .asleep ? 0.6 : 1)
        .opacity(c.status == .offline ? 0.55 : 1)
        .accessibilityElement()
        .accessibilityLabel("\(c.name), \(p.text)")
    }

    /// The Hall-of-Fame body, lit from above.
    private struct Shell: View {
        var shape: String
        var color: Color
        var body: some View {
            ZStack {
                Image("mark-\(shape)-body").resizable().renderingMode(.template).foregroundStyle(color)
                LinearGradient(stops: [.init(color: .white.opacity(0.55), location: 0), .init(color: .white.opacity(0), location: 0.55),
                                       .init(color: .black.opacity(0.12), location: 1)], startPoint: .top, endPoint: .bottom)
                    .mask(Image("mark-\(shape)-body").resizable())
                    .opacity(0.5)
            }
        }
    }
}

/// What shows in the screen cut-out.
private struct ScreenFace: View {
    @Environment(AppStore.self) private var store
    var c: Computer
    var face: BigComputer.Face
    var presence: Presence

    var body: some View {
        ZStack {
            Color(hex: "#101114")
            switch c.status {
            case .creating, .waking, .restarting:
                BootFace(progress: c.status == .creating ? store.backend.provisioning?.createProgress(computerId: c.id) : nil)
            case .asleep, .offline:
                LinearGradient(colors: [Color(hex: "#1D1E22"), Color(hex: "#121316")], startPoint: .topLeading, endPoint: .bottomTrailing)
            default:
                if face == .plain {
                    EmptyView()
                } else if c.isCloud && store.backend.screen == nil {
                    GeometryReader { g in
                        RemoteScreen(cid: c.id).frame(width: max(g.size.width, g.size.height * 1.6), height: max(g.size.height, g.size.width / 1.6))
                            .frame(width: g.size.width, height: g.size.height)
                    }
                } else if c.isCloud, let poster = store.screenFeed(c.id)?.poster {
                    Image(decorative: poster, scale: 1).resizable().scaledToFill()
                } else {
                    TerminalFace(c: c, presence: presence)
                }
            }
        }
    }
}

/// Your own computer doesn't send its screen to the phone; its screen shows what the Agent is doing instead.
private struct TerminalFace: View {
    var c: Computer
    var presence: Presence

    var body: some View {
        GeometryReader { g in
            let fs = max(2, g.size.width * 0.08)
            VStack(alignment: .leading, spacing: fs * 0.32) {
                ForEach(Array(lines.enumerated()), id: \.offset) { _, l in
                    Text(l.text).foregroundStyle(l.color).lineLimit(2)
                }
            }
            .font(.system(size: fs, weight: .semibold, design: .monospaced))
            .padding(.horizontal, g.size.width * 0.07)
            .padding(.top, g.size.height * 0.09)
            .frame(width: g.size.width, height: g.size.height, alignment: .topLeading)
        }
        .background(Color(hex: "#0F1114"))
        .allowsHitTesting(false)
    }

    private struct Line {
        var text: String
        var color: Color
    }
    private static let muted = Color(hex: "#79818C"), ink = Color(hex: "#D6DDD6"), ask = Color(hex: "#5AB0FF")

    private var lines: [Line] {
        switch presence.tone {
        case .need:
            return [Line(text: presence.agent?.name ?? "", color: Self.muted),
                    Line(text: "$ " + (presence.approvalCommand ?? ""), color: Self.ink),
                    Line(text: String(localized: "Allow?"), color: Self.ask)]
        case .live:
            return [Line(text: presence.agent?.name ?? "", color: Self.muted),
                    Line(text: "› " + (presence.workingStep ?? presence.chatTitle ?? ""), color: Self.ink)]
        default:
            // Nothing known to show (no picture seen yet, no Agent at work): the dark screen.
            return []
        }
    }
}

/// Starting up: a thin bar across the dark screen.
private struct BootFace: View {
    var progress: Double?
    var body: some View {
        GeometryReader { g in
            let w = g.size.width * 0.56, h = max(1.5, g.size.height * 0.06)
            ZStack(alignment: .leading) {
                Capsule().fill(.white.opacity(0.18))
                if let progress {
                    Capsule().fill(.white.opacity(0.85)).frame(width: w * max(0.06, progress))
                } else {
                    TimelineView(.animation) { ctx in
                        let t = ctx.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1.6) / 1.6
                        Capsule().fill(.white.opacity(0.85)).frame(width: w * 0.3).offset(x: (w * 1.3) * t - w * 0.3)
                    }
                    .clipShape(Capsule())
                }
            }
            .frame(width: w, height: h)
            .frame(width: g.size.width, height: g.size.height)
        }
    }
}

/// The dashed computer with a plus: a free place for a new one.
struct NewComputerSlot: View {
    var size: CGFloat
    var body: some View {
        let k = size / 24
        ZStack(alignment: .topLeading) {
            Ellipse()
                .fill(EllipticalGradient(colors: [.black.opacity(0.08), .black.opacity(0)], center: .center, startRadiusFraction: 0, endRadiusFraction: 0.5))
                .frame(width: size * 0.84, height: size * 0.11)
                .offset(x: size * 0.08, y: size * 0.76 - size * 0.055)
            Path { p in
                p.addRoundedRect(in: CGRect(x: 3.4 * k, y: 3 * k, width: 17.2 * k, height: 12.2 * k), cornerSize: CGSize(width: 1.6 * k, height: 1.6 * k))
                p.move(to: CGPoint(x: 9 * k, y: 15.2 * k))
                p.addLine(to: CGPoint(x: 8.3 * k, y: 18.2 * k))
                p.addLine(to: CGPoint(x: 15.7 * k, y: 18.2 * k))
                p.addLine(to: CGPoint(x: 15 * k, y: 15.2 * k))
            }
            .stroke(Color(.tertiaryLabel), style: StrokeStyle(lineWidth: 0.3 * k, dash: [0.7 * k, 0.55 * k]))
            Image(systemName: "plus").font(.system(size: 5.4 * k, weight: .medium)).foregroundStyle(.secondary)
                .frame(width: 17.2 * k, height: 12.2 * k).offset(x: 3.4 * k, y: 3 * k)
        }
        .frame(width: size, height: size, alignment: .topLeading)
    }
}
