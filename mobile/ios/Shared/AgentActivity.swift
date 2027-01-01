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
        var requestId: String?
        var canAllowOnce: Bool?
        var canDeny: Bool?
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
    @MainActor static var handle: ((String, String, String) -> Void)?
}

struct AllowIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Allow Once"
    @Parameter(title: "Chat") var chatId: String
    @Parameter(title: "Request") var requestId: String
    init() {}
    init(chatId: String, requestId: String) {
        self.chatId = chatId
        self.requestId = requestId
    }
    func perform() async throws -> some IntentResult {
        await MainActor.run { ApprovalBridge.handle?(chatId, requestId, "once") }
        return .result()
    }
}

struct DenyIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Deny"
    @Parameter(title: "Chat") var chatId: String
    @Parameter(title: "Request") var requestId: String
    init() {}
    init(chatId: String, requestId: String) {
        self.chatId = chatId
        self.requestId = requestId
    }
    func perform() async throws -> some IntentResult {
        await MainActor.run { ApprovalBridge.handle?(chatId, requestId, "deny") }
        return .result()
    }
}
