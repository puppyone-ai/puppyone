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
            ScreenStrip(status: status, feed: store.screenFeed(c.id), openFullScreen: openFullScreen)
            VStack(spacing: 12) {
                if c.isPersonalComputer && !c.status.isUp {
                    Notice(title: c.paused ? "Access paused" : "Computer offline", text: nil)
                } else {
                    ScreenWithControl(cid: c.id)
                        .clipShape(RoundedRectangle(cornerRadius: 20, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: 20).strokeBorder(PO.edge))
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
                    Button("Enable Input") { store.toggleInput(c.id) }
                        .buttonStyle(InkButtonStyle(height: 50))
                        .accessibilityIdentifier("screen-input")
                    Text("Agents may still interact with this screen.")
                        .font(PO.note).foregroundStyle(PO.muted)
                }
            }
            .padding(.horizontal, 16).padding(.top, 4)
        }
    }
}

struct ScreenDisplayMenu: View {
    let feed: ScreenFeed

    var body: some View {
        if !feed.displays.isEmpty {
            Menu {
                ForEach(feed.displays, id: \.id) { display in
                    Button {
                        feed.selectDisplay(display.id)
                    } label: {
                        if display.selected {
                            Label("Display \(Int(display.number))", systemImage: "checkmark")
                        } else {
                            Text("Display \(Int(display.number))")
                        }
                    }
                    .disabled(display.selected)
                }
            } label: {
                Image(systemName: "display.2").frame(width: 44, height: 44)
            }
            .accessibilityLabel("Choose display")
            .accessibilityIdentifier("screen-displays")
        }
    }
}

private struct ScreenStrip: View {
    let status: ScreenStatus
    let feed: ScreenFeed?
    let openFullScreen: () -> Void
    var stop: (() -> Void)?

    var body: some View {
        TabStrip(tab: .screen) {
            HStack(spacing: 10) {
                if let stop {
                    Button(action: stop) {
                        ViewThatFits(in: .horizontal) {
                            Label("Disable Input", systemImage: "stop.circle").fixedSize()
                            Image(systemName: "stop.circle")
                        }
                        .frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
                    }
                    .accessibilityLabel("Disable Input")
                    .accessibilityIdentifier("screen-input")
                } else if status.live {
                    Circle().fill(PO.ok).frame(width: 7, height: 7)
                    ViewThatFits(in: .horizontal) {
                        if let resolution = status.resolution {
                            Text("\(status.label) · \(resolution)").monospacedDigit().fixedSize()
                        }
                        Text(status.label)
                    }
                } else {
                    Text(status.label).lineLimit(2)
                }
                if let feed { ScreenDisplayMenu(feed: feed) }
                if status.live {
                    Button(action: openFullScreen) {
                        ViewThatFits(in: .horizontal) {
                            Label("Full screen", systemImage: "arrow.up.left.and.arrow.down.right").fixedSize()
                            Image(systemName: "arrow.up.left.and.arrow.down.right")
                        }
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .accessibilityLabel("Full screen")
                    .accessibilityIdentifier("screen-fullscreen")
                }
            }
            .buttonStyle(.plain)
        }
    }
}

struct ControlledScreen: View {
    @Environment(AppStore.self) private var store
    let c: Computer
    let feed: ScreenFeed
    let openFullScreen: () -> Void
    @State private var typing = false

    var body: some View {
        VStack(spacing: 0) {
            ScreenStrip(status: store.screenStatus(c.id), feed: feed, openFullScreen: {
                typing = false
                openFullScreen()
            }, stop: { feed.releaseInput() })
            VStack(spacing: 12) {
                ScreenWithControl(cid: c.id)
                    .layoutPriority(1)
                if typing {
                    Spacer(minLength: 0)
                    ScreenKeyboard(feed: feed, name: c.name) { typing = false }
                } else {
                    ScreenTrackpad(feed: feed) { typing = true }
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
              !c.isPersonalComputer || c.status.isUp else { return ScreenStatus(.unavailable) }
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
        canEnableInput(id) && screenFeed(id)?.inputEnabled == true
    }

    func toggleInput(_ id: String) {
        if let feed = screenFeed(id), feed.inputEnabled {
            feed.releaseInput()
        } else if canEnableInput(id) {
            ensureScreen(id).enableInput(remote: capabilities.liveScreen)
        }
    }
}
