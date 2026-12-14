import SwiftUI

/// Explore › Screen (cloud computers only): the computer's screen as a picture on the page, who is using it
/// and on what, then Take Over and full screen. Asleep, the screen is dark with a breathing light.
struct ExploreScreen: View {
    @Environment(AppStore.self) private var store
    var c: Computer
    /// Only a page on (or sliding onto) the screen opens the stream.
    var near: Bool
    @State private var full = false

    var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                // Core's screen service owns its own wake/retry controls. A
                // directory observation is not permission to fake a wake.
                if store.capabilities.liveScreen {
                    live
                } else if c.status == .asleep {
                    asleep
                } else if !c.status.isUp {
                    starting
                } else {
                    live
                }
            }
            .padding(.horizontal, 16)
            .padding(.top, 8)
        }
        .scrollIndicators(.hidden)
        .fullScreenCover(isPresented: $full) { FullScreenView(cid: c.id) }
    }

    private var live: some View {
        let mine = store.navigator.tookOver.contains(c.id)
        return VStack(spacing: 12) {
            Group {
                if near { ScreenWithControl(cid: c.id, radius: 10) } else { Color.black.aspectRatio(16 / 10, contentMode: .fit) }
            }
            .modifier(ShotFrame())
            .padding(.bottom, 12)
            using
            HStack(spacing: 10) {
                Button(mine ? "Give Back" : "Take Over") { store.navigator.toggleTakeOver(c.id) }
                    .buttonStyle(InkButtonStyle(height: 50))
                Button { full = true } label: {
                    Image(systemName: "arrow.up.left.and.arrow.down.right").font(.system(size: 16, weight: .medium))
                }
                .buttonStyle(QuietButtonStyle(height: 50, radius: 12, wide: true))
                .frame(width: 50)
                .accessibilityLabel("Full Screen")
            }
            if mine {
                Text("You’re in control. Drag to move the pointer.").font(PO.text).foregroundStyle(PO.subtle)
                    .padding(.top, 4)
            }
        }
    }

    /// The chat whose Agent is on the computer now; tap to open it.
    @ViewBuilder private var using: some View {
        if let ch = store.directory.chats(on: c.id).first(where: { $0.st == .working || $0.st == .approval }) {
            NavigationLink(value: Route.chat(ch.id)) {
                HStack(spacing: 12) {
                    AgentMark(kind: ch.agent, size: 20)
                    Text(ch.t).foregroundStyle(PO.ink).lineLimit(1)
                    Spacer(minLength: 8)
                    if ch.st == .working { Ring() } else { WaitingDot() }
                    Image(systemName: "chevron.right").font(.system(size: 12, weight: .semibold)).foregroundStyle(PO.subtle)
                        .padding(.leading, 4)
                }
                .font(PO.text)
                .padding(.horizontal, 14)
                .frame(height: 52)
                .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(PO.control))
                .contentShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
            }
            .buttonStyle(.plain)
        } else {
            Text("No Agent is using it.").font(PO.text).foregroundStyle(PO.subtle)
                .frame(maxWidth: .infinity, minHeight: 52)
        }
    }

    private var asleep: some View {
        VStack(spacing: 0) {
            DarkScreen { BreathingLight().padding(.bottom, 10) }
            Text("\(c.name) is asleep").font(PO.title).foregroundStyle(PO.ink).padding(.top, 33)
            Text("It wakes in a few seconds.").font(PO.text).foregroundStyle(PO.subtle).padding(.top, 2)
            if store.capabilities.computerActions {
                Button("Wake") { store.wakeComputer(c.id) }.buttonStyle(QuietButtonStyle()).padding(.top, 18)
            }
        }
    }

    private var starting: some View {
        VStack(spacing: 0) {
            DarkScreen { Ring(size: 18, color: .white).frame(maxHeight: .infinity) }
            Text(c.status.label).font(PO.text).foregroundStyle(PO.muted).padding(.top, 33)
        }
    }
}

/// The screen as a picture on the page: small corners, a hairline and a soft shadow.
private struct ShotFrame: ViewModifier {
    func body(content: Content) -> some View {
        content
            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(PO.line, lineWidth: 1))
            .shadow(color: .black.opacity(0.16), radius: 18, y: 12)
    }
}

/// A screen that is off, with `content` on it.
private struct DarkScreen<Content: View>: View {
    @ViewBuilder var content: Content
    var body: some View {
        RadialGradient(colors: [Color(hex: "#24272C"), Color(hex: "#0E0F12")], center: UnitPoint(x: 0.3, y: 0.15),
                       startRadius: 0, endRadius: 360)
            .aspectRatio(16 / 10, contentMode: .fit)
            .overlay(alignment: .bottom) { content }
            .modifier(ShotFrame())
    }
}

/// Asleep: one amber light breathing slowly, as a sleeping Mac's did (still, with Reduce Motion).
private struct BreathingLight: View {
    @Environment(\.accessibilityReduceMotion) private var still
    var body: some View {
        TimelineView(.animation(minimumInterval: 1 / 15, paused: still)) { ctx in
            let t = ctx.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 3.2) / 3.2
            let k = still ? 1 : 0.625 + 0.375 * cos(t * 2 * .pi)
            Circle().fill(Color(hex: "#E2A538")).frame(width: 5, height: 5)
                .shadow(color: Color(hex: "#E2A538").opacity(0.6), radius: 4)
                .opacity(k)
        }
        .accessibilityHidden(true)
    }
}
