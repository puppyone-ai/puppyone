import Foundation
import SwiftUI

enum AgentKind: String, CaseIterable, Identifiable {
    case puppy, claude, codex, copilot
    var id: String { rawValue }
    var name: String {
        switch self {
        case .puppy: "Puppyone Agent"
        case .claude: "Claude Code"
        case .codex: "Codex"
        case .copilot: "GitHub Copilot"
        }
    }
    var models: [String] {
        switch self {
        case .claude: ["Opus 5.5", "Sonnet 5.5", "Haiku 4.5"]
        default: ["Default"]
        }
    }
    var asset: String { "agent-\(rawValue)" }
    var hasAsset: Bool { self != .copilot }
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
    var folders: [String]
    var sleepAfter: String? = "1 hour"
    /// The Space (Cloud Machine) a Cloud Computer sits in.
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
