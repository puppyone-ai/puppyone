import SwiftUI

/// Display and input both follow the same feed, never the mere existence of a service.
struct ComputerScreen: View {
    @Environment(AppStore.self) private var store
    var c: Computer
    var draft: ComputerDraft
    var openFullScreen: () -> Void

    var body: some View {
        let status = store.screenStatus(c.id)
        VStack(alignment: .leading, spacing: 0) {
            TabStrip {
                HStack(spacing: 7) {
                    if status.live {
                        Circle().fill(PO.ok).frame(width: 7, height: 7)
                    }
                    Text(status.label).fontWeight(.semibold).foregroundStyle(PO.ink)
                    if let resolution = status.resolution {
                        Text(resolution).monospacedDigit().foregroundStyle(PO.muted)
                    }
                }.lineLimit(1)
            } trailing: {
                if status.live {
                    Button(action: openFullScreen) {
                        Label("Full screen", systemImage: "arrow.up.left.and.arrow.down.right")
                            .font(PO.note).foregroundStyle(PO.ink).frame(minHeight: 44)
                    }
                    .buttonStyle(.plain).accessibilityIdentifier("screen-fullscreen")
                }
            }
            VStack(spacing: 12) {
                // Keep the surface mounted while connecting: it owns the feed and retry controls.
                ScreenWithControl(cid: c.id, radius: 20)
                    .clipShape(RoundedRectangle(cornerRadius: 20, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 20).strokeBorder(PO.edge))
                if !store.capabilities.liveScreen && c.status == .asleep && store.capabilities.computerActions {
                    Button("Wake") { store.wakeComputer(c.id) }.buttonStyle(QuietButtonStyle())
                }
                if let message = draft.feedback {
                    Text(message).font(PO.note).foregroundStyle(PO.muted)
                }
                if let id = draft.queuedChat, let ch = store.directory.chat(id), ch.c == c.id {
                    NavigationLink(value: Route.chat(ch.id)) {
                        Label(ch.error == nil ? "View message in \(ch.t)" : "Message failed · \(ch.t)",
                              systemImage: ch.error == nil ? "bubble.left" : "exclamationmark.circle")
                            .lineLimit(1).font(PO.note).foregroundStyle(ch.error == nil ? PO.muted : PO.danger)
                    }
                    .accessibilityIdentifier("screen-message")
                }
                if status.live {
                    let mine = store.inputEnabled(c.id)
                    Button(mine ? "Disable Input" : "Enable Input") { store.toggleInput(c.id) }
                        .buttonStyle(InkButtonStyle(height: 50))
                        .accessibilityIdentifier("screen-input")
                    if mine {
                        Text("You can click and type. Agents may still interact with this screen.")
                            .font(PO.note).foregroundStyle(PO.muted)
                    }
                }
            }
            .padding(.horizontal, 16).padding(.top, 4)
        }
    }
}

struct ScreenStatus: Equatable {
    let label: String
    var resolution: String?
    var live = false

    init(_ state: ScreenState) {
        switch state {
        case .live(let width, let height):
            live = width > 0 && height > 0
            label = live ? String(localized: "Live") : String(localized: "Connecting…")
            if live { resolution = "\(width) × \(height)" }
        case .opening: label = String(localized: "Connecting…")
        case .asleep: label = String(localized: "Asleep")
        case .off: label = String(localized: "Screen off")
        case .planRequired, .unavailable, .noDesktop: label = String(localized: "Screen unavailable")
        case .failed: label = String(localized: "Connection failed")
        }
    }
}

extension AppStore {
    func screenStatus(_ id: String) -> ScreenStatus {
        guard let c = directory.computer(id), c.isCloud else { return ScreenStatus(.unavailable) }
        if capabilities.liveScreen {
            return ScreenStatus(screenFeed(id)?.state ?? .opening(stage: ""))
        }
        if c.status == .asleep { return ScreenStatus(.asleep) }
        return ScreenStatus(c.status.isUp ? .live(width: 1920, height: 1200) : .unavailable)
    }

    func inputEnabled(_ id: String) -> Bool {
        screenStatus(id).live && navigator.tookOver.contains(id)
    }

    func toggleInput(_ id: String) {
        guard screenStatus(id).live else { return }
        navigator.toggleTakeOver(id)
    }
}
