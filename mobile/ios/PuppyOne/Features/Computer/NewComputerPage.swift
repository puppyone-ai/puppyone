import SwiftUI

/// A cloud computer you don't have yet, past the last computer in the pager (and from Computers › New Cloud
/// Computer). It isn't yours yet, so it is only a drawing: the Hall of Fame takes turns on the stand, one
/// computer you don't own after another. One button, no choices. Pressing it stops on the one showing, which
/// fills in, its colour rising from the floor; then its own page opens.
struct NewComputerPage: View {
    @Environment(AppStore.self) private var store
    @Environment(\.accessibilityReduceMotion) private var still
    /// Opens the new computer's page.
    var made: (String) async -> Void

    @State private var turn = 0
    /// The computer the button stopped on (it stays through a failure, so Try Again makes the same one).
    @State private var held: String?
    /// How far its colour has risen, 0…1; nil until the button is pressed.
    @State private var rise: CGFloat?
    @State private var failure: String?
    /// One intent, however many times Try Again is pressed: the cloud makes one computer.
    @State private var operation = UUID().uuidString
    @State private var done = 0

    static let hero: CGFloat = 220
    static let stageHeight: CGFloat = 344
    /// Where the computer's feet stand, from the top of the stage.
    static let floor: CGFloat = 262
    /// places.rs `create_error` for ProjectLimitReached: the button rests until a computer is removed.
    static let noRoom = "Your plan has no room for another cloud computer."

    /// The Hall of Fame without the shapes you already have (all of it once you have every one).
    private var turns: [String] {
        let have = Set(store.directory.computers.map(\.shape))
        let left = store.pickerOrder.filter { !have.contains($0) }
        return left.isEmpty ? store.pickerOrder : left
    }
    private var shape: String {
        let t = turns
        return held ?? (t.isEmpty ? "imacg3" : t[turn % t.count])
    }
    /// It comes in the first colour you don't have yet.
    private var color: String {
        let used = Set(store.directory.computers.map(\.color))
        return store.quietColors.first { !used.contains($0) } ?? store.quietColors.first ?? "#5F6670"
    }
    private var nick: String { store.shape(shape)?.nick ?? "Cloud computer" }
    private var full: Bool { failure == Self.noRoom }

    var body: some View {
        VStack(spacing: 0) {
            Spacer(minLength: 8)
            stage
            pitch.padding(.top, 38)
            Spacer(minLength: 20)
            button.padding(.horizontal, 20).padding(.bottom, 10)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .task(id: rise == nil && failure == nil && !still) { await takeTurns() }
        .onChange(of: store.directory.computers.count) {
            // A computer came or went: what's left of the Hall of Fame, and whether there's room, changed.
            guard rise == nil else { return }
            failure = nil
            held = nil
        }
        .sensoryFeedback(.success, trigger: done)
    }

    // MARK: the stand

    private var stage: some View {
        let tint = Color(hex: color)
        return ZStack(alignment: .top) {
            DotGrid().padding(.horizontal, 24)
            Ellipse()
                .fill(RadialGradient(colors: [rise == nil ? PO.ink.opacity(0.05) : tint.opacity(0.24), .clear],
                                     center: .center, startRadius: 0, endRadius: 150))
                .frame(width: 380, height: 300)
                .offset(y: 28)
                .animation(.easeInOut(duration: 0.6), value: rise == nil)
            Corners().padding(.horizontal, 24)
            Ellipse()
                .stroke(PO.ink.opacity(0.5), style: StrokeStyle(lineWidth: 1, dash: [3, 4]))
                .opacity(0.7)
                .frame(width: 272, height: 44)
                .offset(y: Self.floor - 22)
            exhibit(tint: tint)
                .id(shape)
                .transition(.blurReplace)
            Text("\(store.shape(shape)?.real ?? nick) · \(String(store.shape(shape)?.year ?? 0))")
                .font(PO.text).monospacedDigit()
                .foregroundStyle(PO.subtle)
                .offset(y: 310)
                .id("caption-\(shape)")
                .transition(.opacity)
        }
        .frame(maxWidth: .infinity)
        .frame(height: Self.stageHeight, alignment: .top)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(store.shape(shape)?.real ?? nick), \(String(store.shape(shape)?.year ?? 0))")
    }

    /// The drawing and, while it becomes yours, the real one rising over it behind a bright line.
    private func exhibit(tint: Color) -> some View {
        let h = Self.hero
        let foot = (ComputerMetrics.foot[shape] ?? 21.6) * h / 24
        let r = rise ?? 0
        let it = Computer(id: "new", name: nick, shape: shape, color: color, kind: "cloud", status: .running,
                          size: nil, region: nil, hw: nil, seen: nil, folders: [])
        return ZStack(alignment: .top) {
            GhostComputer(shape: shape, size: h)
            if rise != nil {
                ComputerFigure(it, size: h, presence: .empty, badge: false) {
                    if r >= 1 { StandbyFace() } else { OffFace() }
                }
                .mask(alignment: .bottom) { Rectangle().frame(height: h * r) }
                LinearGradient(stops: [.init(color: .white.opacity(0), location: 0), .init(color: .white, location: 0.25),
                                       .init(color: .white, location: 0.75), .init(color: .white.opacity(0), location: 1)],
                               startPoint: .leading, endPoint: .trailing)
                    .frame(width: h - 28, height: 2)
                    .shadow(color: tint.opacity(0.7), radius: 6)
                    .offset(y: h * (1 - r) - 1)
                    .opacity(r > 0 && r < 1 ? 1 : 0)
            }
        }
        .frame(width: h, height: h)
        .offset(y: Self.floor - foot)
    }

    // MARK: words and the button

    private var pitch: some View {
        VStack(spacing: 6) {
            Text("A computer of your own, in the cloud").font(PO.title).foregroundStyle(PO.ink)
                .lineLimit(1).minimumScaleFactor(0.85)
                .padding(.horizontal, -16)
            // What went wrong takes the second line (places.rs create_error).
            Text(failure ?? String(localized: "Your Agents keep working on it while your phone sleeps."))
                .font(PO.text)
                .foregroundStyle(failure == nil ? PO.subtle : PO.danger)
                .fixedSize(horizontal: false, vertical: true)
        }
        .multilineTextAlignment(.center)
        .padding(.horizontal, 36)
    }

    private var button: some View {
        Button(action: get) {
            HStack(spacing: 10) {
                if rise != nil {
                    Ring(size: 14, color: PO.canvas)
                    Text("Getting \(nick)…")
                } else {
                    Text(failure != nil && !full ? "Try Again" : "Get a Cloud Computer")
                }
            }
        }
        .buttonStyle(InkButtonStyle())
        .disabled(full || !store.capabilities.createComputer)
        .allowsHitTesting(rise == nil)
        .accessibilityIdentifier("new-cloud-computer")
    }

    // MARK: what happens

    private func takeTurns() async {
        guard rise == nil, failure == nil, !still else { return }
        while !Task.isCancelled {
            try? await Task.sleep(for: .seconds(2.6))
            if Task.isCancelled { return }
            withAnimation(.easeInOut(duration: 0.76)) { turn += 1 }
        }
    }

    private func get() {
        let shape = self.shape, color = self.color, nick = self.nick
        held = shape
        failure = nil
        rise = 0
        let started = ContinuousClock.now
        Task {
            // One frame with nothing risen yet, so the colour is seen rising from the floor.
            try? await Task.sleep(for: .milliseconds(30))
            withAnimation(still ? nil : .easeOut(duration: 1.5)) { rise = 0.85 }
            do {
                let id = try await store.createComputer(name: nick, shape: shape, color: color, size: "Small · 2 vCPU · 4 GB",
                                                        region: "Singapore", operation: operation)
                // Let the colour finish rising, then its screen comes on.
                let left = Duration.seconds(1.5) - (ContinuousClock.now - started)
                if left > .zero && !still { try? await Task.sleep(for: left) }
                withAnimation(still ? nil : .easeOut(duration: 0.3)) { rise = 1 }
                done += 1
                try? await Task.sleep(for: .milliseconds(still ? 200 : 700))
                await made(id)
                // Back here later: the next one, from the start.
                rise = nil
                held = nil
                operation = UUID().uuidString
            } catch {
                failure = (error as? MobileError).map(\.text) ?? error.localizedDescription
                withAnimation(still ? nil : .easeIn(duration: 0.45)) { rise = 0 }
                try? await Task.sleep(for: .milliseconds(still ? 0 : 450))
                rise = nil
            }
        }
    }
}

/// Its screen before it's yours: off.
private struct OffFace: View {
    var body: some View {
        LinearGradient(colors: [Color(hex: "#1D1E22"), Color(hex: "#121316")], startPoint: .topLeading, endPoint: .bottomTrailing)
    }
}

/// Its screen once it's yours: dim glass with a cursor waiting.
private struct StandbyFace: View {
    @Environment(\.accessibilityReduceMotion) private var still
    var body: some View {
        GeometryReader { g in
            TimelineView(.periodic(from: .now, by: 0.55)) { ctx in
                let on = still || Int(ctx.date.timeIntervalSinceReferenceDate / 0.55) % 2 == 0
                Rectangle().fill(Color(hex: "#CFE3D2").opacity(on ? 0.85 : 0))
                    .frame(width: max(1, g.size.width * 0.07), height: g.size.height * 0.12)
                    .offset(x: g.size.width * 0.12, y: g.size.height * 0.16)
            }
        }
        .background(RadialGradient(colors: [Color(hex: "#262A31"), Color(hex: "#0F1114")], center: UnitPoint(x: 0.3, y: 0.2),
                                   startRadius: 0, endRadius: 120))
    }
}

/// Four hairline corners around the stand, like a viewfinder.
private struct Corners: View {
    var body: some View {
        Canvas { ctx, size in
            let l: CGFloat = 16, w = size.width, h = size.height
            var p = Path()
            for (x, y, dx, dy) in [(0, 0, 1, 1), (w, 0, -1, 1), (0, h, 1, -1), (w, h, -1, -1)] as [(CGFloat, CGFloat, CGFloat, CGFloat)] {
                p.move(to: CGPoint(x: x + dx * l, y: y))
                p.addLine(to: CGPoint(x: x, y: y))
                p.addLine(to: CGPoint(x: x, y: y + dy * l))
            }
            ctx.stroke(p, with: .color(PO.subtle.opacity(0.7)), lineWidth: 1.2)
        }
        .allowsHitTesting(false)
    }
}

/// A fine dot grid under the stand, fading out from the middle.
private struct DotGrid: View {
    static let tick = Color(light: (0x2D2B26, 0.22), dark: (0xFFFFFF, 0.2))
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
        .opacity(0.6)
        .allowsHitTesting(false)
    }
}
