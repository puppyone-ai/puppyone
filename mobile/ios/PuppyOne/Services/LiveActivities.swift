import ActivityKit
import Foundation

/// Keeps one Live Activity per chat that is working or waiting for you, and ends it when the chat is done.
/// Local actions require the exact request the person saw. APNs only prompts reconciliation.
@MainActor
enum LiveActivities {
    private static var last: [String: AgentActivityAttributes.ContentState] = [:]

    static func sync(_ store: AppStore) {
        guard ActivityAuthorizationInfo().areActivitiesEnabled else {
            ActivityTokens.reset()
            return
        }
        let live = Activity<AgentActivityAttributes>.activities
        ActivityTokens.reconcile(live, store: store)
        for ch in store.directory.allChats {
            let existing = live.first { $0.attributes.chatId == ch.id }
            if ch.directoryOnly && ch.st != .done { continue }
            guard let c = store.directory.computer(ch.c) else { continue }
            let turn = ch.activityTurn
            switch ch.st {
            case .working, .approval:
                let step = turn?.steps.last.map { "\($0.v) \($0.o)" } ?? "Thinking"
                let state = AgentActivityAttributes.ContentState(
                    state: ch.st == .approval ? "approval" : "working",
                    title: ch.t,
                    step: step,
                    startedAt: turn?.startedAt ?? .now,
                    command: ch.st == .approval ? turn?.ask?.cmd : nil,
                    requestId: ch.st == .approval ? ch.approvalId : nil,
                    canAllowOnce: ch.approvalActions?.permits(.once),
                    canDeny: ch.approvalActions?.permits(.deny)
                )
                if last[ch.id] == state, existing?.content.state == state { continue }
                let alert = ch.st == .approval && last[ch.id]?.requestId != ch.approvalId
                last[ch.id] = state
                let relevanceScore: Double = ch.st == .approval ? 100 : 50
                if let a = existing {
                    let activityId = a.id
                    let alertTitle = alert && !store.pushReady && store.preferences.notifyNeedsMe ? "PuppyOne" : nil
                    let alertBody = alert ? "An Agent needs your attention." : nil
                    Task {
                        await updateActivity(
                            id: activityId,
                            state: state,
                            relevanceScore: relevanceScore,
                            alertTitle: alertTitle,
                            alertBody: alertBody
                        )
                    }
                } else {
                    let content = ActivityContent(state: state, staleDate: nil, relevanceScore: relevanceScore)
                    let attrs = AgentActivityAttributes(
                        chatId: ch.id,
                        agent: ch.a,
                        agentName: ch.agent.name,
                        computerName: c.name,
                        computerShape: c.shape,
                        computerColor: c.color
                    )
                    #if PUPPYONE_MOBILE_PUSH
                    let pushType: PushType? = store.backend is any PushRegistration ? .token : nil
                    #else
                    let pushType: PushType? = nil
                    #endif
                    if let activity = try? Activity.request(attributes: attrs, content: content, pushType: pushType) {
                        ActivityTokens.watch(activity, store: store)
                    } else if pushType != nil {
                        _ = try? Activity.request(attributes: attrs, content: content)
                    }
                }
            default:
                guard let a = existing else { continue }
                let activityId = a.id
                let state = AgentActivityAttributes.ContentState(
                    state: "done",
                    title: ch.t,
                    step: "Done",
                    startedAt: turn?.startedAt ?? .now,
                    command: nil
                )
                last[ch.id] = nil
                Task {
                    await endActivity(id: activityId, state: state, dismissAfter: 60 * 10)
                }
            }
        }
        for a in live where store.directory.chat(a.attributes.chatId) == nil {
            let activityId = a.id
            Task {
                await endActivity(id: activityId, state: nil, dismissAfter: nil)
            }
        }
    }

    private nonisolated static func updateActivity(
        id: String,
        state: AgentActivityAttributes.ContentState,
        relevanceScore: Double,
        alertTitle: String?,
        alertBody: String?
    ) async {
        guard let activity = Activity<AgentActivityAttributes>.activities.first(where: { $0.id == id }) else { return }
        let content = ActivityContent(state: state, staleDate: nil, relevanceScore: relevanceScore)
        let alertConfig: AlertConfiguration? = alertTitle.map {
            AlertConfiguration(title: LocalizedStringResource(stringLiteral: $0),
                               body: LocalizedStringResource(stringLiteral: alertBody ?? ""),
                               sound: .default)
        }
        await activity.update(content, alertConfiguration: alertConfig)
    }

    private nonisolated static func endActivity(
        id: String,
        state: AgentActivityAttributes.ContentState?,
        dismissAfter seconds: TimeInterval?
    ) async {
        guard let activity = Activity<AgentActivityAttributes>.activities.first(where: { $0.id == id }) else { return }
        let content = state.map { ActivityContent(state: $0, staleDate: nil) }
        let policy: ActivityUIDismissalPolicy = seconds.map { .after(.now.addingTimeInterval($0)) } ?? .immediate
        await activity.end(content, dismissalPolicy: policy)
    }
}
