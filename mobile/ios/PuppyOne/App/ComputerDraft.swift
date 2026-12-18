import Foundation
import Observation

/// A draft belongs to one computer, even while the tab that renders it is absent.
@MainActor @Observable
final class ComputerDraft {
    var chat = ""
    var files = ""
    var instruction = ""
    var recipient: String?
    var feedback: String?
    var queuedChat: String?

    func choose(_ id: String) {
        recipient = id
        feedback = nil
        queuedChat = nil
    }
}

extension AppStore {
    /// A screen stream does not identify a foreground Agent. The user addresses an actual chat.
    func recipients(on cid: String) -> [ChatModel] {
        directory.chats(on: cid).filter { !$0.teammate && $0.st == .working && !$0.directoryOnly }
    }

    func queueInstruction(_ draft: ComputerDraft, on cid: String) {
        let text = draft.instruction.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, draft === navigator.draft(for: cid) else { return }
        guard let id = draft.recipient, let target = recipients(on: cid).first(where: { $0.id == id }) else {
            draft.feedback = String(localized: "Choose a running chat. Your message is still here.")
            return
        }
        guard send(id, text: text) else {
            draft.feedback = target.error ?? String(localized: "Couldn’t send. Your message is still here.")
            return
        }
        draft.instruction = ""
        draft.queuedChat = id
        draft.feedback = nil
    }

    func reconcilePlaces(_ next: [Computer]) {
        for old in directory.computers {
            let computer = next.first { $0.id == old.id }
            if old.isPersonalHost && computer?.status.isUp != true {
                navigator.tookOver.remove(old.id)
                screens.removeValue(forKey: old.id)?.close()
            }
            let removed = computer == nil
            let removedPaths = Set(old.folderLabels.keys).subtracting(computer?.folderLabels.keys.map { $0 } ?? [])
            let removedGrants = Set(old.folders).subtracting(computer?.folders ?? [])
            guard removed || (old.isPersonalHost && (!removedPaths.isEmpty || !removedGrants.isEmpty)) else { continue }
            let invalid = Set(directory.chats(on: old.id).filter { chat in
                removed || chat.f.map(removedGrants.contains) == true
            }.map(\.id))
            for chat in directory.chats(on: old.id) where invalid.contains(chat.id) {
                chatCoalescer.cancel(chat.id)
                reads.dropPending(chat.id)
                snapshotGate.invalidate(for: chat.id)
                retiring.remove(chat.id)
                open.removeValue(forKey: chat.id)?.leave()
                navigator.removeChatRoutes(chat.id)
            }
            directory.removeChats { invalid.contains($0.id) }
            if !removed {
                navigator.revokeFolders(on: old, paths: removedPaths, agents: removedGrants)
                continue
            }
            navigator.removeComputerRoutes(old.id)
            filesState[old.id] = nil
            computerAgents[old.id] = nil
            screens.removeValue(forKey: old.id)?.close()
        }
    }

    func refreshPersonal() { (backend as? any PersonalHistory)?.refreshPersonal() }

    /// Explicit user action only: unlike the cloud directory, this contacts a personal Host.
    func loadPersonalChats(_ computer: Computer, folder: String) async throws {
        guard let service = backend as? any PersonalHistory, computer.canSend(in: folder) else { throw ServiceUnavailable() }
        let draft = navigator.draft(for: computer.id)
        let rows = try await service.personalHistory(computer: computer.id, folder: folder)
        guard !Task.isCancelled, signedIn, let current = directory.computer(computer.id), current.canSend(in: folder),
              navigator.draft(for: computer.id) === draft else { return }
        let existing = directory.allChats
        let scoped = existing.filter { $0.c == computer.id && $0.f == folder }
        var seen = Set(scoped.compactMap(\.sessionId))
        let fresh = rows.compactMap { row -> ChatModel? in
            guard row.computerId == computer.id, seen.insert(row.id).inserted else { return nil }
            let key = "\(computer.id):\(folder):\(row.id)"
            guard directory.chat(key) == nil else { return nil }
            return ChatModel(id: key, c: computer.id, f: folder, a: AgentKind(agentId: row.agentId).rawValue,
                             t: row.title, tm: Chat.parseDate(row.updatedAt).map(Chat.compactTime) ?? "",
                             st: row.summaryState, sessionId: row.id, updated: Chat.parseDate(row.updatedAt))
        }
        directory.setChats(existing + fresh)
        recomputePresence()
    }
}
