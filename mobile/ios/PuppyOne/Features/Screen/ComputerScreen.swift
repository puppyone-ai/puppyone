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
            TabStrip(tab: .screen) {
                HStack(spacing: 10) {
                    if status.live {
                        Circle().fill(PO.ok).frame(width: 7, height: 7)
                        ViewThatFits(in: .horizontal) {
                            if let resolution = status.resolution {
                                Text("\(status.label) · \(resolution)").monospacedDigit().fixedSize()
                            }
                            Text(status.label)
                        }
                        Button(action: openFullScreen) {
                            ViewThatFits(in: .horizontal) {
                                Label("Full screen", systemImage: "arrow.up.left.and.arrow.down.right").fixedSize()
                                Image(systemName: "arrow.up.left.and.arrow.down.right")
                            }
                            .frame(minWidth: 44, minHeight: 44)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Full screen")
                        .accessibilityIdentifier("screen-fullscreen")
                    } else {
                        Text(status.label).lineLimit(2)
                    }
                }
            }
            VStack(spacing: 12) {
                if c.isPersonalHost && !c.status.isUp {
                    Notice(title: c.paused ? "Access paused" : "Computer offline", text: nil)
                } else {
                    ScreenWithControl(cid: c.id, radius: 20)
                        .clipShape(RoundedRectangle(cornerRadius: 20, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: 20).strokeBorder(PO.edge))
                }
                if let feed = store.screenFeed(c.id), feed.displays.count > 1 {
                    Menu("Choose display") {
                        ForEach(feed.displays, id: \.self) { id in Button(id) { feed.selectDisplay(id) } }
                    }
                }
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
                if status.live && store.canEnableInput(c.id) {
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
        guard let c = directory.computer(id), c.hasScreenRoute,
              !c.isPersonalHost || c.status.isUp else { return ScreenStatus(.unavailable) }
        if capabilities.liveScreen {
            return ScreenStatus(screenFeed(id)?.state ?? .opening(stage: ""))
        }
        if c.status == .asleep { return ScreenStatus(.asleep) }
        return ScreenStatus(c.status.isUp ? .live(width: 1920, height: 1200) : .unavailable)
    }

    func canEnableInput(_ id: String) -> Bool {
        screenStatus(id).live && (!capabilities.liveScreen || screenFeed(id)?.canControl == true)
    }

    func inputEnabled(_ id: String) -> Bool {
        canEnableInput(id) && navigator.tookOver.contains(id)
    }

    func toggleInput(_ id: String) {
        let enable = !navigator.tookOver.contains(id)
        guard !enable || canEnableInput(id) else { return }
        if enable && capabilities.liveScreen && screenFeed(id)?.control(true) != true { return }
        navigator.toggleTakeOver(id)
    }
}
