import SwiftUI
import UIKit

// MARK: the screen on the island

/// A cloud computer's live screen, hung on the Dynamic Island while its chat is open.
/// Collapsed: the island grows two ears (the computer, a live thumbnail). Pulled down: it grows into the screen.
/// This is the app's own drawing matched to the island's shape; the system island API cannot show video.
struct IslandScreen: View {
    @Environment(AppStore.self) private var store
    @State private var drag: CGFloat = 0
    @State private var fullScreen: String?

    static let earsWidth: CGFloat = 212
    static var panelWidth: CGFloat { Island.screenWidth - 22 }
    static var panelHeight: CGFloat { 44 + (panelWidth - 24) * 10 / 16 + 12 + 44 + 10 + 5 + 10 }

    var body: some View {
        if let ch = store.islandChat, let c = store.directory.computer(ch.c) {
            let expanded = store.navigator.islandExpanded
            let p: CGFloat = expanded ? max(0, min(1, 1 + min(0, drag) / 240)) : min(1, max(0, drag) / 240)
            let w = Self.earsWidth + (Self.panelWidth - Self.earsWidth) * p
            let h = Island.height + (Self.panelHeight - Island.height) * p
            let r = Island.height / 2 + (44 - Island.height / 2) * p
            ZStack(alignment: .top) {
                Rectangle().fill(.black)
                IslandEars(chat: ch, computer: c)
                    .frame(width: Self.earsWidth, height: Island.height)
                    .opacity(Double(max(0, 1 - p * 3)))
                if p > 0.2 {
                    IslandPanel(chat: ch, computer: c, fullScreen: { fullScreen = c.id }, collapse: collapse)
                        .frame(width: Self.panelWidth, height: Self.panelHeight)
                        .opacity(Double(min(1, (p - 0.2) * 2)))
                }
            }
            .frame(width: w, height: h, alignment: .top)
            .clipShape(RoundedRectangle(cornerRadius: r, style: .continuous))
            .shadow(color: .black.opacity(0.25 * p), radius: 20, y: 10)
            // The island sits in the status bar, where a pull down belongs to Notification Center: collapsed,
            // the ears also catch a pull that starts just below them.
            .padding(.horizontal, expanded ? 0 : 12)
            .padding(.bottom, expanded ? 0 : 30)
            .contentShape(expanded ? AnyShape(RoundedRectangle(cornerRadius: r, style: .continuous)) : AnyShape(Rectangle()))
            .onTapGesture { if !expanded { open() } }
            .gesture(
                DragGesture(minimumDistance: 4)
                    .onChanged { drag = $0.translation.height }
                    .onEnded { v in
                        let end = v.predictedEndTranslation.height
                        withAnimation(.spring(duration: 0.45, bounce: 0.15)) {
                            store.navigator.islandExpanded = expanded ? end > -90 : end > 70
                            drag = 0
                        }
                    }
            )
            .padding(.top, Island.top)
            .ignoresSafeArea()
            // While the screen hangs on the island, the first pull from the top opens it, not Notification Center.
            .defersSystemGestures(on: .top)
            .fullScreenCover(item: Binding(get: { fullScreen.map { IdentifiedString(id: $0) } }, set: { fullScreen = $0?.id })) { s in
                FullScreenView(cid: s.id)
            }
        }
    }

    private func open() { withAnimation(.spring(duration: 0.45, bounce: 0.15)) { store.navigator.islandExpanded = true } }
    private func collapse() { withAnimation(.spring(duration: 0.45, bounce: 0.15)) { store.navigator.islandExpanded = false } }
}

struct IdentifiedString: Identifiable { var id: String }

private struct IslandEars: View {
    @Environment(AppStore.self) private var store
    var chat: ChatModel
    var computer: Computer
    var body: some View {
        HStack {
            ComputerMark(computer, size: 20, busy: store.directory.isBusy(computer.id))
            Spacer()
            Group {
                if !store.capabilities.liveScreen { RemoteScreen(cid: computer.id, off: !computer.status.isUp) }
                // Live only while its Agent works (the computer is awake then); a glance never wakes it.
                else if chat.st == .working { LiveScreenView(cid: computer.id, compact: true) }
                else { Image(systemName: "display").font(.system(size: 15)).foregroundStyle(.white.opacity(0.7)).frame(maxWidth: .infinity, maxHeight: .infinity) }
            }
                .frame(width: 44, height: 27.5)
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
        }
        .padding(.leading, 12).padding(.trailing, 5)
    }
}

private struct IslandPanel: View {
    @Environment(AppStore.self) private var store
    var chat: ChatModel
    var computer: Computer
    var fullScreen: () -> Void
    var collapse: () -> Void

    var body: some View {
        let mine = store.inputEnabled(computer.id)
        VStack(spacing: 0) {
            HStack {
                ComputerMark(computer, size: 16, busy: store.directory.isBusy(computer.id))
                Text(computer.name).font(.footnote.weight(.semibold))
                Spacer()
                Circle().fill(mine ? PO.amber : PO.muted).frame(width: 7, height: 7)
                Text(mine ? String(localized: "Input enabled") : store.screenStatus(computer.id).label)
                    .font(.footnote.weight(.medium)).foregroundStyle(.white.opacity(0.6))
            }
            .padding(.horizontal, 10)
            .frame(height: 44)
            ScreenWithControl(cid: computer.id)
                .clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
            HStack(spacing: 10) {
                Button {
                    store.toggleInput(computer.id)
                } label: {
                    Label(mine ? "Disable Input" : "Enable Input", systemImage: mine ? "arrow.uturn.backward" : "hand.raised.fill")
                        .font(.body.weight(.semibold)).frame(maxWidth: .infinity, minHeight: 44)
                }
                .background(Capsule().fill(.white.opacity(0.15)))
                .disabled(!store.canEnableInput(computer.id))
                Button(action: fullScreen) {
                    Image(systemName: "arrow.up.left.and.arrow.down.right").font(.subheadline.weight(.medium)).frame(width: 44, height: 44)
                }
                .background(Circle().fill(.white.opacity(0.15)))
            }
            .buttonStyle(.plain)
            .padding(.top, 12)
            Capsule().fill(.white.opacity(0.35)).frame(width: 36, height: 5).padding(.top, 10)
                .frame(maxWidth: .infinity, minHeight: 15).contentShape(Rectangle())
                .onTapGesture(perform: collapse)
        }
        .padding(.horizontal, 12)
        .padding(.bottom, 10)
        .foregroundStyle(.white)
        .environment(\.colorScheme, .dark)
    }
}

/// The screen, plus the pointer you drive after taking over (drag moves it, tap clicks).
struct ScreenWithControl: View {
    @Environment(AppStore.self) private var store
    var cid: String
    /// The corners of whatever clips it, for the ring shown while you're in control.
    var radius: CGFloat = 18

    var body: some View {
        let computer = store.directory.computer(cid)
        let enabled = store.inputEnabled(cid)
        Group {
            if store.capabilities.liveScreen {
                LiveScreenView(cid: cid)
            } else {
                RemoteScreen(cid: cid, off: !(computer?.status.isUp ?? false), showCursor: !enabled)
            }
        }
        .overlay {
            if enabled, let feed = store.screenFeed(cid) {
                RoundedRectangle(cornerRadius: radius, style: .continuous)
                    .strokeBorder(PO.amber, lineWidth: 1.5).allowsHitTesting(false)
                ScreenCursor(feed: feed, embedded: store.capabilities.liveScreen && computer?.isPersonalHost == true)
                    .allowsHitTesting(false)
                ScreenTouchSurface(feed: feed)
            }
        }
    }
}

private struct ScreenCursor: View {
    let feed: ScreenFeed
    let embedded: Bool

    var body: some View {
        GeometryReader { g in
            let p = feed.pointer.point(in: g.size)
            if embedded {
                // Personal video already carries the host cursor. Mark the click target without a second arrow.
                Circle().strokeBorder(PO.amber, lineWidth: 2)
                    .frame(width: 14, height: 14).position(p)
            } else {
                // Keep the tip on the actual pixel even at the right and bottom edges.
                let flipX = p.x > g.size.width - 15
                let flipY = p.y > g.size.height - 19
                Image(systemName: "cursorarrow")
                    .resizable()
                    .frame(width: 13, height: 17)
                    .foregroundStyle(.black)
                    .shadow(color: .white, radius: 0.5)
                    .scaleEffect(x: flipX ? -1 : 1, y: flipY ? -1 : 1)
                    .offset(x: p.x - (flipX ? 13 : 0), y: p.y - (flipY ? 17 : 0))
            }
        }
        .accessibilityHidden(true)
    }
}

// MARK: the remote computer's own screen

/// Drawn in proportions of its width, so one drawing serves the island ear, the panel and full screen.
struct RemoteScreen: View {
    var cid: String
    var off = false
    var showCursor = true

    var body: some View {
        GeometryReader { g in
            let w = g.size.width, h = g.size.height
            TimelineView(.animation(minimumInterval: 1.0 / 30, paused: off)) { ctx in
                let t = ctx.date.timeIntervalSinceReferenceDate
                ZStack(alignment: .topLeading) {
                    LinearGradient(colors: [Color(hex: "#DCE5F0"), Color(hex: "#EFE6DD")], startPoint: .topLeading, endPoint: .bottomTrailing)
                    Rectangle().fill(.white.opacity(0.6)).frame(height: w * 0.034)
                    windows(w: w, h: h, t: t)
                    if !off && showCursor {
                        let p = Self.cursor(t: t, w: w, h: h)
                        Image(systemName: "cursorarrow").font(.system(size: max(6, w * 0.03))).foregroundStyle(.black)
                            .shadow(color: .white, radius: 0.5)
                            .offset(x: p.x, y: p.y)
                    }
                }
            }
        }
        .aspectRatio(16 / 10, contentMode: .fit)
        .saturation(off ? 0.25 : 1)
        .brightness(off ? -0.15 : 0)
        .environment(\.colorScheme, .light)
    }

    static func cursor(t: Double, w: CGFloat, h: CGFloat) -> CGPoint {
        let keys: [(Double, CGFloat, CGFloat)] = [(0, 0.56, 0.46), (0.3, 0.31, 0.62), (0.55, 0.70, 0.30), (0.8, 0.48, 0.70), (1, 0.56, 0.46)]
        let f = t.truncatingRemainder(dividingBy: 7) / 7
        for i in 0..<(keys.count - 1) where f >= keys[i].0 && f <= keys[i + 1].0 {
            let a = keys[i], b = keys[i + 1]
            var k = (f - a.0) / (b.0 - a.0)
            k = k * k * (3 - 2 * k)
            return CGPoint(x: (a.1 + (b.1 - a.1) * k) * w, y: (a.2 + (b.2 - a.2) * k) * h)
        }
        return CGPoint(x: 0.56 * w, y: 0.46 * h)
    }

    @ViewBuilder
    private func windows(w: CGFloat, h: CGFloat, t: Double) -> some View {
        let blink = Int(t / 0.55) % 2 == 0
        switch cid {
        case "todo":
            win("localhost:5173 · 我的健身", x: 0.05, y: 0.09, ww: 0.58, wh: 0.74, w: w, h: h) {
                VStack(alignment: .leading, spacing: w * 0.006) {
                    Text("我的健身").font(.system(size: w * 0.032, weight: .bold))
                    Text("最近 8 周训练量（kg）").font(.system(size: w * 0.024)).foregroundStyle(Color(hex: "#8A8782"))
                    bars([40, 55, 48, 62, 58, 70, 66, 82], color: Color(hex: "#2a78d6"), grow: off ? nil : t, w: w)
                }
            }
            win("Terminal", x: 0.53, y: 0.42, ww: 0.42, wh: 0.5, w: w, h: h) {
                Text("$ npm run build\n> vite build\n✓ 38 modules transformed\n\(blink && !off ? "▍" : " ")")
                    .font(.system(size: w * 0.021, design: .monospaced)).foregroundStyle(Color(hex: "#55524D"))
            }
        case "bondi":
            win("dashboard", x: 0.1, y: 0.12, ww: 0.66, wh: 0.7, w: w, h: h) {
                VStack(alignment: .leading, spacing: w * 0.01) {
                    Text("Orders").font(.system(size: w * 0.032, weight: .bold))
                    bars([30, 42, 38, 51, 47, 60, 55, 64], color: Color(hex: "#5D7D9C"), grow: nil, w: w)
                }
            }
        case "p44":
            win("site — index.html", x: 0.08, y: 0.1, ww: 0.76, wh: 0.76, w: w, h: h) { lines([70, 52, 84, 40, 66, 74, 30, 58], w: w) }
        case "issues":
            win("github.com · puppy-issues", x: 0.1, y: 0.1, ww: 0.7, wh: 0.78, w: w, h: h) {
                VStack(alignment: .leading, spacing: 0) {
                    Text("Issues").font(.system(size: w * 0.032, weight: .bold))
                    lines([80, 64, 72, 58, 76, 50], w: w)
                }
            }
        default:
            win("Finder", x: 0.12, y: 0.14, ww: 0.64, wh: 0.66, w: w, h: h) { lines([60, 45, 70], w: w) }
        }
    }

    private func win<C: View>(_ title: String, x: CGFloat, y: CGFloat, ww: CGFloat, wh: CGFloat, w: CGFloat, h: CGFloat, @ViewBuilder content: () -> C) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: w * 0.009) {
                ForEach(0..<3, id: \.self) { _ in Circle().fill(Color(hex: "#D5D2CD")).frame(width: w * 0.013, height: w * 0.013) }
                Text(title).font(.system(size: w * 0.023)).foregroundStyle(Color(hex: "#77746F")).lineLimit(1).padding(.leading, w * 0.01)
            }
            .padding(.horizontal, w * 0.016)
            .frame(maxWidth: .infinity, minHeight: w * 0.044, maxHeight: w * 0.044, alignment: .leading)
            .background(Color(hex: "#F1F0EE"))
            content()
                .padding(.horizontal, w * 0.03).padding(.vertical, w * 0.024)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
        .frame(width: w * ww, height: h * wh)
        .background(Color.white)
        .clipShape(RoundedRectangle(cornerRadius: w * 0.014))
        .shadow(color: .black.opacity(0.18), radius: w * 0.02, y: w * 0.015)
        .offset(x: w * x, y: h * y)
    }

    private func bars(_ hs: [CGFloat], color: Color, grow: Double?, w: CGFloat) -> some View {
        HStack(alignment: .bottom, spacing: w * 0.011) {
            ForEach(Array(hs.enumerated()), id: \.offset) { i, v in
                let k: CGFloat = (i == hs.count - 1 && grow != nil) ? 0.25 + 0.75 * CGFloat((sin(grow! * 2 * .pi / 4.8) + 1) / 2) : 1
                UnevenRoundedRectangle(topLeadingRadius: w * 0.007, topTrailingRadius: w * 0.007).fill(color)
                    .frame(height: w * 0.15 * v / 100 * k)
            }
        }
        .frame(height: w * 0.15, alignment: .bottom)
        .padding(.top, w * 0.02)
    }

    private func lines(_ ws: [CGFloat], w: CGFloat) -> some View {
        VStack(alignment: .leading, spacing: w * 0.016) {
            ForEach(Array(ws.enumerated()), id: \.offset) { _, p in
                Capsule().fill(Color(hex: "#E6E4E0")).frame(width: w * 0.5 * p / 100, height: w * 0.014)
            }
        }
        .padding(.top, w * 0.016)
    }
}

// MARK: full screen

struct FullScreenView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    var cid: String
    @State private var typing = false

    var body: some View {
        let mine = store.inputEnabled(cid)
        ZStack(alignment: .top) {
            Color.black.ignoresSafeArea()
            ScreenWithControl(cid: cid).frame(maxWidth: .infinity, maxHeight: .infinity)
            HStack(spacing: 12) {
                Button { dismiss() } label: { Image(systemName: "xmark").frame(width: 40, height: 40) }
                    .buttonStyle(.glass).buttonBorderShape(.circle)
                Text(store.directory.computer(cid)?.name ?? "").font(.headline).foregroundStyle(.white)
                Spacer()
                if mine {
                    Button { typing.toggle() } label: { Image(systemName: typing ? "keyboard.chevron.compact.down" : "keyboard").frame(width: 40, height: 40) }
                        .buttonStyle(.glass).buttonBorderShape(.circle)
                }
                Button { store.toggleInput(cid) } label: {
                    Label(mine ? "Disable Input" : "Enable Input", systemImage: mine ? "arrow.uturn.backward" : "hand.raised.fill").padding(.horizontal, 6)
                }
                .buttonStyle(.glass)
                .disabled(!store.canEnableInput(cid))
            }
            .padding(.horizontal, 16).padding(.top, 8)
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            VStack(spacing: 0) {
                if mine && typing, let feed = store.screenFeed(cid) {
                    ScreenKeyboard(feed: feed, name: store.directory.computer(cid)?.name ?? "") {
                        typing = false
                    }
                    .padding(.horizontal, 16)
                }
                ComputerDock(fullScreen: cid) { dismiss() }
            }
        }
        .environment(\.colorScheme, .dark)
        .onChange(of: mine) { if !mine { typing = false } }
        .onAppear { Orientation.set(.landscapeRight) }
        .onDisappear { Orientation.set(.portrait) }
        .statusBarHidden()
    }
}
