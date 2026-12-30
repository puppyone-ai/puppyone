import Foundation

extension CoreBackend {
    private var pushPlatform: String {
        #if DEBUG
        "apns-sandbox"
        #else
        "apns"
        #endif
    }

    func updatePush(token: String, approvals: Bool, finished: Bool) async -> Bool {
        await core?.updatePush(platform: pushPlatform, token: token, approvals: approvals, finished: finished) ?? false
    }

    func updateActivity(token: String, activity: String, computer: String, session: String, enabled: Bool) async -> Bool {
        guard targets[computer]?.kind == .cloud else { return false }
        return await core?.updateActivity(platform: pushPlatform, token: token, activity: activity,
                                          computer: computer, session: session, enabled: enabled) ?? false
    }
}
