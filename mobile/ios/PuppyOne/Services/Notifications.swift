import Foundation
import UIKit
import UserNotifications

/// Local notifications posted while the app is backgrounded.
@MainActor
enum Notifications {
    static func notifyDone(_ ch: ChatModel, enabled: Bool) {
        guard enabled else { return }
        post(title: "\(ch.agent.name) finished", body: ch.t)
    }

    static func notifyNeedsYou(_ ch: ChatModel, enabled: Bool) {
        guard enabled else { return }
        post(title: "\(ch.agent.name) needs you", body: ch.turns.last?.ask?.cmd ?? ch.t)
    }

    private static func post(title: String, body: String) {
        guard UIApplication.shared.applicationState != .active else { return }
        let content = UNMutableNotificationContent()
        content.title = title
        content.body = body
        UNUserNotificationCenter.current().add(
            UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil)
        )
    }
}
