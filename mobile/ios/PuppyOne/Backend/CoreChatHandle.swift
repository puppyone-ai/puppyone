import Foundation

/// Off-main-thread reader that calls `live.info()` and merges turns via `TurnCache`
/// on its own actor executor so the main thread only performs `ChatModel.apply`.
actor CoreChatReader {
    private let live: LiveChat
    private var turnCache = TurnCache()

    init(live: LiveChat) { self.live = live }

    func readSnapshot() -> ChatSnapshot {
        dispatchPrecondition(condition: .notOnQueue(.main))
        let info = ChatSignpost.measureBridgeRead { live.info() }
        let turns = ChatSignpost.measureTurnMerge {
            turnCache.merge(turns: info.turns, pendingPrompt: info.pendingPrompt, approval: info.approval)
        }
        // A message that could not go stays on the page with why; nothing works on it.
        let sending = info.pendingPrompt != nil && info.error == nil
        let state: ChatState = info.approval != nil
            ? .approval
            : (info.running || info.submitting || sending) ? .working : .done
        return ChatSnapshot(
            turns: turns,
            state: state,
            sessionId: info.sessionId,
            title: info.title,
            timeLabel: nil,
            approvalId: info.approval?.requestId,
            canAllowAlways: info.approval?.canAllowAlways ?? true,
            teammate: info.teammate,
            error: info.error,
            loading: info.loading,
            reaching: info.reach.map { $0 == .connecting ? .connecting : .waking }
        )
    }
}

final class ChatListener: ChatEvents, Sendable {
    private let onChange: @MainActor @Sendable () -> Void
    init(onChange: @escaping @MainActor @Sendable () -> Void) { self.onChange = onChange }
    func changed() {
        let cb = onChange
        Task { @MainActor in cb() }
    }
}

@MainActor
final class CoreChatHandle: ChatHandle {
    private let live: LiveChat
    private let reader: CoreChatReader

    init(live: LiveChat) {
        self.live = live
        self.reader = CoreChatReader(live: live)
    }

    func snapshot() async -> ChatSnapshot {
        await reader.readSnapshot()
    }

    func send(text: String, attachments: [String]) throws {
        try live.send(text: text)
    }

    func stop() { live.stop() }

    func approve(requestId: String, decision: Decision) {
        live.approve(
            requestId: requestId,
            decision: decision == .once ? .once : decision == .always ? .always : .deny
        )
    }

    func leave() { live.leave() }
}
