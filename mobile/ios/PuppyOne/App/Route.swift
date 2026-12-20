import Foundation

/// Where the phone can go. The stack lives in `AppStore` so actions (send a new chat, open a file) can navigate.
enum Route: Hashable {
    case chat(String)
    /// A computer: its chats, files and (a cloud computer's) screen as tabs at the bottom, the composer above them.
    /// Which tab shows is `Navigator.computerTab`.
    case computer(String)
    /// Its settings (name, look, size, sleep, restart, delete), from the gear at the top right.
    case computerSettings(String)
    /// Its history (your own computer's: what changed in git), from the top of its Files.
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

    /// Only content belongs to a tab's history. Settings, terminals and sheets are transient.
    var detailTab: ComputerTab? {
        switch self {
        case .chat: .chats
        case .folder, .file, .history, .commit, .diff: .files
        default: nil
        }
    }

    var computerId: String? {
        switch self {
        case .computer(let c), .computerSettings(let c), .history(let c),
             .folder(let c, _), .file(let c, _),
             .commit(let c, _), .diff(let c, _, _), .terminal(let c, _): c
        default: nil
        }
    }
}

/// A computer's three views, the tabs at the bottom of its page. Its settings are not one of them: they open from
/// the gear at the top right.
enum ComputerTab: String, CaseIterable { case chats = "Chats", files = "Files", screen = "Screen" }
enum Appearance: String, CaseIterable { case system = "System", light = "Light", dark = "Dark" }
enum Decision: Sendable { case once, always, deny }

/// Where a new chat will work: a computer and, optionally, one of its folders.
struct Place: Hashable {
    var cid: String
    var folder: String?
}
