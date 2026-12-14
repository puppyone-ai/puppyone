import ActivityKit
import AppIntents
import Foundation

/// One chat's Live Activity: who is working, on which computer, and what they are doing now.
struct AgentActivityAttributes: ActivityAttributes {
    struct ContentState: Codable, Hashable {
        var state: String          // working, approval, done
        var title: String
        var step: String
        var startedAt: Date
        var command: String?
    }
    var chatId: String
    var agent: String              // puppy, claude, codex
    var agentName: String
    var computerName: String
    var computerShape: String
    var computerColor: String
}

/// The app sets this at launch; Allow / Deny on the island run it in the app's process.
enum ApprovalBridge {
    @MainActor static var handle: ((String, String) -> Void)?
}

struct AllowIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Allow Once"
    @Parameter(title: "Chat") var chatId: String
    init() {}
    init(chatId: String) { self.chatId = chatId }
    func perform() async throws -> some IntentResult {
        await MainActor.run { ApprovalBridge.handle?(chatId, "once") }
        return .result()
    }
}

struct DenyIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Deny"
    @Parameter(title: "Chat") var chatId: String
    init() {}
    init(chatId: String) { self.chatId = chatId }
    func perform() async throws -> some IntentResult {
        await MainActor.run { ApprovalBridge.handle?(chatId, "deny") }
        return .result()
    }
}
