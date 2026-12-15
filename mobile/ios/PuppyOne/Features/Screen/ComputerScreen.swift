import SwiftUI

/// A computer's Screen tab (cloud computers only): the screen as a picture on the page, who is using it and on
/// what, then Take Over and full screen. The stream opens only while this tab shows. Asleep, the screen is dark
/// with a breathing light.
struct ComputerScreen: View {
    @Environment(AppStore.self) private var store
    var c: Computer
    /// The Agent the last word from the box went to.
    var sentTo: String?
    @State private var full = false

    var body: some View {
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
        .padding(.top, 10)
        .fullScreenCover(isPresented: $full) { FullScreenView(cid: c.id) }
    }

    private var live: some View {
        let mine = store.navigator.tookOver.contains(c.id)
        return VStack(spacing: 12) {
            ScreenWithControl(cid: c.id, radius: 20)
                .modifier(ShotFrame())
                .padding(.bottom, 2)
            using
            if let sentTo {
                Label("Sent to \(sentTo)", systemImage: "checkmark.circle.fill")
                    .font(PO.note).foregroundStyle(PO.muted)
                    .labelStyle(SentLabel())
                    .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 6)
                    .transition(.opacity)
                    .accessibilityIdentifier("screen-sent")
            }
            HStack(spacing: 10) {
                Button(mine ? "Give Back" : "Take Over") { store.navigator.toggleTakeOver(c.id) }
                    .buttonStyle(InkButtonStyle(height: 50))
                Button { full = true } label: {
                    Image(systemName: "arrow.up.left.and.arrow.down.right").font(.system(size: 16, weight: .medium))
                }
                .buttonStyle(QuietButtonStyle(height: 50, wide: true))
                .frame(width: 50)
                .accessibilityLabel("Full Screen")
            }
            if mine {
                Text("You’re in control. Drag to move the pointer.").font(PO.text).foregroundStyle(PO.subtle)
                    .padding(.top, 4)
            }
        }
    }

    /// The chat whose Agent is on the computer now (two lines: what, and who is on it); tap to open it.
    @ViewBuilder private var using: some View {
        if let ch = store.directory.chats(on: c.id).first(where: { $0.st == .working || $0.st == .approval }) {
            NavigationLink(value: Route.chat(ch.id)) {
                HStack(spacing: 12) {
                    AgentMark(kind: ch.agent, size: 22)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(ch.t).font(PO.text.weight(.semibold)).foregroundStyle(PO.ink).lineLimit(1)
                        Text(ch.st == .working ? "\(ch.agent.name) is using it" : "\(ch.agent.name) needs you")
                            .font(PO.note).foregroundStyle(ch.st == .working ? PO.subtle : PO.amber).lineLimit(1)
                    }
                    Spacer(minLength: 8)
                    if ch.st == .working { Ring() } else { WaitingDot() }
                    Image(systemName: "chevron.right").font(.system(size: 12, weight: .semibold)).foregroundStyle(PO.subtle)
                        .padding(.leading, 2)
                }
                .padding(.horizontal, 14)
                .frame(minHeight: 60)
                .background(RoundedRectangle(cornerRadius: 18, style: .continuous).fill(PO.surface))
                .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(PO.edge, lineWidth: 1))
                .contentShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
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

/// The screen as a picture on the page: large corners and a 1 pt edge (v6: no shadow on black).
private struct ShotFrame: ViewModifier {
    func body(content: Content) -> some View {
        content
            .clipShape(RoundedRectangle(cornerRadius: 20, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 20, style: .continuous).strokeBorder(PO.edge, lineWidth: 1))
    }
}

/// "Sent to …" after a word from the box: a green check, then the words.
private struct SentLabel: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 8) {
            configuration.icon.foregroundStyle(PO.ok)
            configuration.title
        }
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
