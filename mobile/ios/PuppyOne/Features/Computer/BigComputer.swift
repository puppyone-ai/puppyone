import SwiftUI

/// A computer, big, as the app shows it: `ComputerFigure` with what the store knows about it —
/// what its Agent is doing, and in the screen the last picture seen or the Agent's work.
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

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("BigComputer")
        #endif
        let p = store.directory.presence[c.id] ?? .empty
        ComputerFigure(c, size: size, presence: p, badge: badge) {
            ScreenFace(c: c, face: face, presence: p)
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
                BootFace(progress: c.status == .creating ? store.createProgress(c.id) : nil)
            case .asleep, .offline, .retained, .notCreated, .pausing:
                LinearGradient(colors: [Color(hex: "#1D1E22"), Color(hex: "#121316")], startPoint: .topLeading, endPoint: .bottomTrailing)
            default:
                if face == .plain {
                    EmptyView()
                } else if c.isCloud && !store.capabilities.liveScreen {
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

