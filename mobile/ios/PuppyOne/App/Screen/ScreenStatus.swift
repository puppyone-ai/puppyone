import Foundation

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
