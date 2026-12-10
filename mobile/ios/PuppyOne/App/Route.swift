import Foundation

/// Where the phone can go. The stack lives in `AppStore` so actions (send a new chat, open a file) can navigate.
enum Route: Hashable {
    case chat(String)
    /// A computer's page: its chats, and the row of all computers in the bar.
    case computer(String)
    /// What's on it: files, screen, settings.
    case computerDetails(String)
    /// Its history (your own computer's: what changed in git), reached from its settings.
    case history(String)
    case folder(String, [String])
    case file(String, [String])
    case commit(String, String)
    case diff(String, String?, String)
    case computers
    case newComputer
    case useOwnComputer
    case settings
    case terminal(String, String?)

    var computerId: String? {
        switch self {
        case .computer(let c), .computerDetails(let c), .history(let c), .folder(let c, _), .file(let c, _),
             .commit(let c, _), .diff(let c, _, _), .terminal(let c, _): c
        default: nil
        }
    }
}

enum ComputerTab: String, CaseIterable { case files = "Files", screen = "Screen", settings = "Settings" }
enum Appearance: String, CaseIterable { case system = "System", light = "Light", dark = "Dark" }
enum Decision: Sendable { case once, always, deny }

/// Where a new chat will work: a computer and, optionally, one of its folders.
struct Place: Hashable {
    var cid: String
    var folder: String?
}
