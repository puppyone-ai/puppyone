import Foundation

/// Off-main-thread reader that applies revisioned updates and merges turns via `TurnCache`
/// on its own actor executor so the main thread only performs `ChatModel.apply`.
actor CoreChatReader {
    private let live: LiveChat
    private var turnCache = TurnCache()
    private var revision: UInt64 = 0
    private var rows: [String: TurnInfo] = [:]

    init(live: LiveChat) { self.live = live }

    func readSnapshot() -> ChatSnapshot {
        dispatchPrecondition(condition: .notOnQueue(.main))
        let update = ChatSignpost.measureBridgeRead { live.readUpdate(after: revision) }
        revision = update.revision
        let info = update.info
        let turns = ChatSignpost.measureTurnMerge {
            if update.reset { rows.removeAll(keepingCapacity: true) }
            for row in info.turns { rows[row.id] = row }
            let ordered = update.order.compactMap { rows[$0] }
            if rows.count != ordered.count { rows = Dictionary(uniqueKeysWithValues: ordered.map { ($0.id, $0) }) }
            return turnCache.merge(turns: ordered, outgoing: info.outgoing, approval: info.approval)
        }
        let state: ChatState = switch info.progress {
        case .idle: .done
        case .working, .question: .working
        case .queued: .queued
        case .approval: .approval
        }
        return ChatSnapshot(
            turns: turns,
            state: state,
            sessionId: info.sessionId,
            title: info.title,
            timeLabel: nil,
            approvalId: info.approval?.actionId,
            readOnly: info.readOnly,
            error: info.error,
            loading: info.loading,
            reaching: info.reach.map { $0 == .connecting ? .connecting : .waking },
            needsAnswer: info.progress == .question,
            activityRowId: info.activityRowId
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
final class CoreChatHandle: ChatSubmissionRetry, ChatSelection {
    func refreshHistory() -> Bool { live.refreshHistory() }

    func choose(cliId: String?, model: String?, effort: String?) -> Bool {
        live.choose(cliId: cliId, model: model, effort: effort)
    }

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
        // These are relative paths in this chat's Host workspace, not uploads from the phone.
        if attachments.isEmpty { try live.send(text: text) }
        else { try live.sendWorkspaceFiles(text: text, paths: attachments) }
    }

    func retryRefused(requestId: String) throws { try live.retryRefused(requestId: requestId) }

    func stop() { live.stop() }

    func approve(requestId: String, decision: Decision) {
        live.approve(
            action: requestId,
            decision: decision == .once ? .once : decision == .always ? .always : .deny
        )
    }

    func leave() { live.leave() }
}
