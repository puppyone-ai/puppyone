import ActivityKit
import Foundation

/// Keeps one Live Activity per chat that is working or waiting for you, and ends it when the chat is done.
/// Started and updated locally while the app runs; a real backend would push updates through APNs.
@MainActor
enum LiveActivities {
    private static var last: [String: AgentActivityAttributes.ContentState] = [:]

    static func sync(_ store: AppStore) {
        guard ActivityAuthorizationInfo().areActivitiesEnabled else { return }
        let live = Activity<AgentActivityAttributes>.activities
        for ch in store.directory.allChats {
            let existing = live.first { $0.attributes.chatId == ch.id }
            guard let c = store.directory.computer(ch.c) else { continue }
            let turn = ch.turns.last
            switch ch.st {
            case .working, .approval:
                let step = turn?.steps.last.map { "\($0.v) \($0.o)" } ?? "Thinking"
                let state = AgentActivityAttributes.ContentState(
                    state: ch.st == .approval ? "approval" : "working",
                    title: ch.t, step: step,
                    startedAt: turn?.startedAt ?? .now,
                    command: ch.st == .approval ? turn?.ask?.cmd : nil)
                if last[ch.id] == state, existing != nil { continue }
                let alert = ch.st == .approval && last[ch.id]?.state != "approval"
                last[ch.id] = state
                let content = ActivityContent(state: state, staleDate: nil, relevanceScore: ch.st == .approval ? 100 : 50)
                if let a = existing {
                    Task {
                        await a.update(content, alertConfiguration: alert
                            ? AlertConfiguration(title: "\(ch.agent.name) needs you", body: "\(state.command ?? "")", sound: .default) : nil)
                    }
                } else {
                    let attrs = AgentActivityAttributes(chatId: ch.id, agent: ch.a, agentName: ch.agent.name, computerName: c.name,
                                                        computerShape: c.shape, computerColor: c.color)
                    _ = try? Activity.request(attributes: attrs, content: content)
                }
            default:
                guard let a = existing else { continue }
                let state = AgentActivityAttributes.ContentState(state: "done", title: ch.t, step: "Done",
                                                                 startedAt: turn?.startedAt ?? .now, command: nil)
                last[ch.id] = nil
                Task { await a.end(ActivityContent(state: state, staleDate: nil), dismissalPolicy: .after(.now.addingTimeInterval(60 * 10))) }
            }
        }
        for a in live where store.directory.chat(a.attributes.chatId) == nil {
            Task { await a.end(nil, dismissalPolicy: .immediate) }
        }
    }
}
