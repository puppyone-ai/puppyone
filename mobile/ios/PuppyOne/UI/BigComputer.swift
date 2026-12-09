import SwiftUI

// The computer as an object: its Hall-of-Fame body in its colour, and in the screen cut-out what is on its
// screen (a cloud computer's real picture) or what its Agent is doing (your own computers don't send theirs).

/// What a computer is up to, said once: the dot and line under its name, the badge on its screen.
struct Presence: Equatable {
    enum Tone: Equatable { case need, live, asleep, off, boot, on }
    var tone: Tone
    /// The whole line, on the computer's page.
    var text: String
    /// The short one, under a tile on Home.
    var short: String
    /// Whether any chat on this computer is actively working.
    var hasWorking: Bool = false
    /// Summary of the highlighted chat (needing approval or working), without holding full turns.
    var chatId: String?
    var agent: AgentKind?
    var chatTitle: String?
    var approvalCommand: String?
    var workingStep: String?
    var canDecideApproval: Bool = false

    static let empty = Presence(tone: .on, text: "", short: "")
}

extension Store {
    /// Recomputes `presence` for every computer; skips publishing when unchanged.
    func recomputePresence() {
        var byComputer: [String: [Chat]] = [:]
        for ch in chats {
            byComputer[ch.c, default: []].append(ch)
        }
        var next: [String: Presence] = [:]
        next.reserveCapacity(computers.count)
        for c in computers {
            next[c.id] = computePresence(for: c, chats: byComputer[c.id] ?? [])
        }
        if next != presence {
            presence = next
        }
    }

    private func computePresence(for c: Computer, chats mine: [Chat]) -> Presence {
        let hasWorking = mine.contains { $0.st == .working }
        switch c.status {
        case .creating, .waking, .restarting:
            return Presence(tone: .boot, text: c.status.label, short: c.status.label, hasWorking: hasWorking)
        default: break
        }
        if let ask = mine.first(where: { $0.st == .approval }) {
            let canDecideNow = isSample || (open[ask.id] != nil && ask.approvalId != nil)
            return Presence(
                tone: .need,
                text: String(localized: "\(ask.agent.name) needs you"),
                short: String(localized: "Needs you"),
                hasWorking: hasWorking,
                chatId: ask.id,
                agent: ask.agent,
                chatTitle: ask.t,
                approvalCommand: ask.turns.last?.ask?.cmd,
                canDecideApproval: canDecideNow
            )
        }
        if let work = mine.first(where: { $0.st == .working }) {
            let step = work.turns.last?.steps.last.map { "\($0.v) \($0.o)" } ?? work.t
            return Presence(
                tone: .live,
                text: String(localized: "\(work.agent.name) is working"),
                short: String(localized: "Working"),
                hasWorking: true,
                chatId: work.id,
                agent: work.agent,
                chatTitle: work.t,
                workingStep: step
            )
        }
        if c.status == .asleep {
            return Presence(tone: .asleep, text: String(localized: "Asleep · wakes when you send"), short: String(localized: "Asleep"))
        }
        if c.status == .offline {
            return Presence(tone: .off, text: c.statusText, short: String(localized: "Offline"))
        }
        let kind = c.isCloud ? (c.region.map { String(localized: "Cloud · \($0)") } ?? String(localized: "Cloud computer"))
            : (c.hw ?? String(localized: "Your computer"))
        let count = mine.count == 1 ? String(localized: "1 chat") : String(localized: "\(mine.count) chats")
        return Presence(
            tone: .on,
            text: kind,
            short: mine.first?.tm.nilIfEmpty ?? (mine.isEmpty ? String(localized: "No chats") : count)
        )
    }

    /// The one line under a chat's title: what it is doing now, what it wants, or how it ended.
    func preview(_ ch: Chat) -> String {
        let t = ch.turns.last
        switch ch.st {
        case .working:
            if let s = t?.steps.last { return "\(s.v) \(s.o)" }
            return String(localized: "Thinking…")
        case .approval:
            if let cmd = t?.ask?.cmd { return String(localized: "Wants to run \(cmd)") }
        case .queued:
            return String(localized: "Waiting for \(computer(ch.c)?.name ?? "the computer")")
        default: break
        }
        if let a = t?.a.first(where: { $0.t == "p" || $0.t == "li" }) { return Self.plain(a.text) }
        if let md = t?.mdBlocks.lazy.compactMap({ $0.plainText }).first(where: { !$0.isEmpty }) { return md }
        if let owner = ch.owner { return "\(ch.agent.name) · \(owner)" }
        return ch.agent.name
    }

    private static func plain(_ s: String) -> String {
        s.replacingOccurrences(of: "**", with: "").replacingOccurrences(of: "`", with: "")
    }
}

private extension String { var nilIfEmpty: String? { isEmpty ? nil : self } }

private extension MdBlockInfo {
    /// A paragraph's words, for a one-line preview.
    var plainText: String? {
        guard case .paragraph(let spans, _, _) = self else { return nil }
        return spans.map(\.text).joined().trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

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

/// A computer, big: body, highlight, the floor under it, and a real screen.
struct BigComputer: View {
    @Environment(Store.self) private var store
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
        self.c = c; self.size = size; self.face = face; self.badge = badge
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
        let p = store.presence[c.id] ?? .empty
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
    @Environment(Store.self) private var store
    var c: Computer
    var face: BigComputer.Face
    var presence: Presence

    var body: some View {
        ZStack {
            Color(hex: "#101114")
            switch c.status {
            case .creating, .waking, .restarting:
                BootFace(progress: c.status == .creating ? store.createProgress[c.id] : nil)
            case .asleep, .offline:
                LinearGradient(colors: [Color(hex: "#1D1E22"), Color(hex: "#121316")], startPoint: .topLeading, endPoint: .bottomTrailing)
            default:
                if face == .plain {
                    EmptyView()
                } else if c.isCloud && store.isSample {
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

    private struct Line { var text: String; var color: Color }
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
                p.move(to: CGPoint(x: 9 * k, y: 15.2 * k)); p.addLine(to: CGPoint(x: 8.3 * k, y: 18.2 * k))
                p.addLine(to: CGPoint(x: 15.7 * k, y: 18.2 * k)); p.addLine(to: CGPoint(x: 15 * k, y: 15.2 * k))
            }
            .stroke(Color(.tertiaryLabel), style: StrokeStyle(lineWidth: 0.3 * k, dash: [0.7 * k, 0.55 * k]))
            Image(systemName: "plus").font(.system(size: 5.4 * k, weight: .medium)).foregroundStyle(.secondary)
                .frame(width: 17.2 * k, height: 12.2 * k).offset(x: 3.4 * k, y: 3 * k)
        }
        .frame(width: size, height: size, alignment: .topLeading)
    }
}

/// The computers in the bar of a computer's page, as a wheel: the current one sits in a glass lens in the
/// middle, its neighbours slide in and out beside it as you page, fading towards the edges. Tap one to go there.
struct ComputersCarousel: View {
    @Environment(Store.self) private var store
    /// The pager's position, in pages (fractional while you swipe).
    var pos: CGFloat
    var current: String
    var select: (String) -> Void
    static let step: CGFloat = 46
    static let width: CGFloat = 232

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("ComputersCarousel")
        #endif
        let list = store.computers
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
                                if store.presence[c.id]?.tone == .need {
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
