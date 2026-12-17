import ActivityKit
import Foundation

/// ActivityKit rotates tokens independently from the app's APNs token. Never
/// forward one until the app registration and the real session both exist.
@MainActor
final class ActivityTokens {
    typealias Live = Activity<AgentActivityAttributes>
    private static var observers: [String: ActivityTokens] = [:]
    private var updates: Task<Void, Never>?
    private var lifetime: Task<Void, Never>?
    private var token: String?
    private let service: any PushRegistration
    private let activity: String
    private let computer: String
    private let session: String

    private init(_ live: Live, service: any PushRegistration, computer: String, session: String) {
        self.service = service
        self.activity = live.id
        self.computer = computer
        self.session = session
        updates = Task { [weak self] in
            if let token = live.pushToken { await self?.register(token) }
            for await token in live.pushTokenUpdates {
                guard !Task.isCancelled else { return }
                await self?.register(token)
            }
        }
        lifetime = Task { [weak self] in
            for await state in live.activityStateUpdates {
                guard !Task.isCancelled else { return }
                if state == .ended || state == .dismissed {
                    self?.stop(unregister: true)
                    return
                }
            }
        }
    }

    private func register(_ data: Data) async {
        let value = data.map { String(format: "%02x", $0) }.joined()
        guard value != token, !Task.isCancelled else { return }
        token = value
        let accepted = await service.updateActivity(token: value, activity: activity, computer: computer,
                                                    session: session, enabled: true)
        if !accepted && !Task.isCancelled { stop(unregister: false) }
    }

    private func stop(unregister: Bool) {
        Self.observers[activity] = nil
        lifetime?.cancel()
        updates?.cancel()
        guard unregister, let token else { return }
        Task {
            _ = await service.updateActivity(token: token, activity: activity, computer: computer,
                                             session: session, enabled: false)
        }
    }

    static func reset() {
        // App unregistration invalidates every child atomically on the server.
        for observer in Array(observers.values) { observer.stop(unregister: false) }
    }

    static func reconcile(_ activities: [Live], store: AppStore) {
        guard store.pushReady else {
            reset()
            return
        }
        let ids = Set(activities.map(\.id))
        for (id, observer) in observers where !ids.contains(id) { observer.stop(unregister: true) }
        for live in activities { watch(live, store: store) }
    }

    static func watch(_ live: Live, store: AppStore) {
        guard store.pushReady, observers[live.id] == nil, let service = store.backend as? any PushRegistration,
              let chat = store.directory.chat(live.attributes.chatId), chat.st == .working || chat.st == .approval,
              let session = chat.sessionId ?? (chat.id.hasPrefix("new-") ? nil : chat.id) else { return }
        observers[live.id] = ActivityTokens(live, service: service, computer: chat.c, session: session)
    }
}
