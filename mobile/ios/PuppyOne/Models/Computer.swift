import Foundation
import SwiftUI

/// Bundled marks are presentation hints, not a list of permitted providers.
struct AgentKind: RawRepresentable, CaseIterable, Identifiable, Hashable, Sendable {
    let rawValue: String
    init?(rawValue: String) {
        guard !rawValue.isEmpty else { return nil }
        self.rawValue = rawValue
    }
    init(agentId: String) { rawValue = agentId }
    init(cloudId: String) {
        switch cloudId {
        case "puppyone-agent", "cloud_pi": self = .puppy
        case "github-copilot": self = .copilot
        case "claude-code": self = .claude
        default: self.init(agentId: cloudId)
        }
    }
    static let puppy = AgentKind(agentId: "puppy")
    static let claude = AgentKind(agentId: "claude")
    static let codex = AgentKind(agentId: "codex")
    static let copilot = AgentKind(agentId: "copilot")
    static let allCases: [AgentKind] = [.puppy, .claude, .codex, .copilot]
    var id: String { rawValue }
    var name: String {
        switch self {
        case .puppy: "Puppyone Agent"
        case .claude: "Claude Code"
        case .codex: "Codex"
        case .copilot: "GitHub Copilot"
        default:
            switch rawValue {
            case "puppyone-agent", "cloud_pi": "Puppyone Agent"
            case "github-copilot": "GitHub Copilot"
            case "claude-code": "Claude Code"
            case "antigravity", "google-antigravity": "Antigravity"
            case "gemini", "gemini-cli": "Gemini"
            case "opencode", "opencode-native": "OpenCode"
            case "cursor": "Cursor"
            case "hermes": "Hermes"
            case "pi": "Pi"
            case "workbuddy", "workbuddy-china", "workbuddy-international": "WorkBuddy"
            default: rawValue
            }
        }
    }
    var models: [String] {
        switch self {
        case .claude: ["Opus 5.5", "Sonnet 5.5", "Haiku 4.5"]
        default: ["Default"]
        }
    }
    var asset: String {
        switch rawValue {
        case "puppyone-agent", "cloud_pi": "agent-puppy"
        case "claude-code": "agent-claude"
        case "copilot": "agent-github-copilot"
        case "google-antigravity": "agent-antigravity"
        case "gemini-cli": "agent-gemini"
        case "opencode-native": "agent-opencode"
        case "workbuddy-china", "workbuddy-international": "agent-workbuddy"
        default: "agent-\(rawValue)"
        }
    }
    var hasAsset: Bool {
        guard !rawValue.isEmpty, rawValue.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-") }) else { return false }
        return UIImage(named: asset) != nil
    }
    func mark(iconKey: String?) -> AgentKind {
        guard let iconKey, let hint = AgentKind(rawValue: iconKey), hint.hasAsset else { return self }
        return hint
    }
}

struct ShapeInfo: Decodable, Equatable {
    /// The name a computer of this shape gets once it is yours ("Bondi").
    var nick: String
    var screen: [Double]?
    var led: [Double]?
    /// The real computer it is drawn after, and its year (`ComputerShape::real_name`, `year`).
    var real: String?
    var year: Int?
}

enum ComputerStatus: String, Codable {
    case unknown, running, online, asleep, offline, waking, restarting, creating
    var label: String {
        switch self {
        case .unknown: "Status unavailable"
        case .running: "Running"
        case .online: "Online"
        case .asleep: "Asleep"
        case .offline: "Offline"
        case .waking: "Waking…"
        case .restarting: "Restarting…"
        case .creating: "Setting up…"
        }
    }
    var isUp: Bool { self == .running || self == .online }
}

struct Computer: Decodable, Identifiable, Hashable {
    var id: String
    var name: String
    var shape: String
    var color: String
    var kind: String          // "local" or "cloud"
    var status: ComputerStatus
    var size: String?
    var region: String?
    var hw: String?
    var seen: String?
    // Granted folders use stable IDs; sample folders already have display names.
    var folders: [String]
    var folderLabels: [String: String] = [:]
    var registration: String?
    var entryFolder: String?
    var paused = false
    var isPersonalHost: Bool { !isCloud && id.hasPrefix("device:") }
    var hasScreenRoute: Bool { isCloud || isPersonalHost }
    var noPaths: Bool { isPersonalHost && folderLabels.isEmpty }
    var canStartChat: Bool { !isPersonalHost || (!paused && status.isUp && !folders.isEmpty) }
    func label(for folder: String) -> String { folderLabels[folder] ?? folder }
    func validFolder(_ id: String?) -> String? {
        if let id { return folders.contains(id) ? id : nil }
        return isPersonalHost && folders.count != 1 ? nil : folders.first
    }
    func displayPath(_ path: [String]) -> [String] {
        guard isPersonalHost, let first = path.first else { return path }
        return [label(for: first)] + path.dropFirst()
    }
    func canSend(in folder: String?) -> Bool {
        !isPersonalHost || (canStartChat && folder.map(folders.contains) == true)
    }
    func canChatHere(_ path: [String]) -> Bool {
        if isPersonalHost { return path.count == 1 && canSend(in: path.first) }
        return !folders.isEmpty || path.isEmpty
    }
    func chatRoot(_ path: [String]) -> String? {
        if isPersonalHost { return path.first }
        return folders.isEmpty ? nil : path.joined(separator: "/")
    }
    var sleepAfter: String? = "1 hour"
    /// Display names may repeat. Only the organization ID identifies the owner.
    var organizationId: String?
    var space: String?
    var updated: Date?

    var isCloud: Bool { kind == "cloud" }
    var statusText: String {
        status == .offline ? "Offline · last seen \(seen ?? "a while ago")" : status.label
    }
    enum CodingKeys: String, CodingKey { case id, name, shape, color, kind, status, size, region, hw, seen, folders }
}

extension Color {
    init(hex: String) {
        var s = hex.trimmingCharacters(in: .whitespaces)
        if s.hasPrefix("#") { s.removeFirst() }
        let v = UInt64(s, radix: 16) ?? 0x888888
        self.init(.sRGB, red: Double((v >> 16) & 0xFF) / 255, green: Double((v >> 8) & 0xFF) / 255, blue: Double(v & 0xFF) / 255, opacity: 1)
    }
}

extension Array where Element == SpaceInfo {
    /// A refresh may invalidate a choice. It cannot retarget an existing operation.
    func creationDestination(_ selectedId: String?) -> SpaceInfo? {
        let matches = filter {
            $0.canCreateProjects && !$0.id.isEmpty && (selectedId == nil || $0.id == selectedId)
        }
        return matches.count == 1 ? matches.first : nil
    }
}
