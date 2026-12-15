import Foundation
import Observation

/// Observable user preferences backed by `UserDefaults` (persisted across launches in live mode).
@MainActor @Observable
final class Preferences {
    private enum Key {
        static let appearance = "puppyone.pref.appearance"
        static let notifyFinish = "puppyone.pref.notifyFinish"
        static let notifyNeedsMe = "puppyone.pref.notifyNeedsMe"
        static let notifySleepWake = "puppyone.pref.notifySleepWake"
        static let askBeforeCommands = "puppyone.pref.askBeforeCommands"
        static let lastComputer = "puppyone.nav.lastComputer"
    }

    @ObservationIgnored private let defaults: UserDefaults?

    var appearance: Appearance {
        didSet {
            defaults?.set(appearance.rawValue, forKey: Key.appearance)
        }
    }

    var notifyFinish: Bool {
        didSet {
            defaults?.set(notifyFinish, forKey: Key.notifyFinish)
        }
    }

    var notifyNeedsMe: Bool {
        didSet {
            defaults?.set(notifyNeedsMe, forKey: Key.notifyNeedsMe)
        }
    }

    var notifySleepWake: Bool {
        didSet {
            defaults?.set(notifySleepWake, forKey: Key.notifySleepWake)
        }
    }

    var askBeforeCommands: Bool {
        didSet {
            defaults?.set(askBeforeCommands, forKey: Key.askBeforeCommands)
        }
    }

    /// The computer the person was in when they left (nil: Home). The app opens there next time.
    var lastComputer: String? {
        didSet {
            guard lastComputer != oldValue else { return }
            defaults?.set(lastComputer, forKey: Key.lastComputer)
        }
    }

    init(defaults: UserDefaults? = .standard) {
        self.defaults = defaults
        if let raw = defaults?.string(forKey: Key.appearance), let parsed = Appearance(rawValue: raw) {
            self.appearance = parsed
        } else {
            self.appearance = .system
        }
        self.notifyFinish = defaults?.object(forKey: Key.notifyFinish) as? Bool ?? true
        self.notifyNeedsMe = defaults?.object(forKey: Key.notifyNeedsMe) as? Bool ?? true
        self.notifySleepWake = defaults?.object(forKey: Key.notifySleepWake) as? Bool ?? false
        self.askBeforeCommands = defaults?.object(forKey: Key.askBeforeCommands) as? Bool ?? true
        self.lastComputer = defaults?.string(forKey: Key.lastComputer)
    }

    /// Ephemeral preferences that never read or write `UserDefaults` (used in sample mode and demos).
    static func ephemeral() -> Preferences {
        Preferences(defaults: nil)
    }
}
