import Foundation
import Observation

/// A draft belongs to one computer, even while the tab that renders it is absent.
@MainActor @Observable
final class ComputerDraft {
    let picker = HostAgentPicker()
    var chat = ""
    var references: [String] = [] {
        didSet { folderReferences.formIntersection(references) }
    }
    var folderReferences: Set<String> = []
    private var parked: [String?: (text: String, files: [String], folders: Set<String>)] = [:]
    var files = ""
    var instruction = ""
    var recipient: String?
    var feedback: String?
    var queuedChat: String?

    /// Never transfer unsent text or file references to another grant.
    func switchFolder(from old: String?, to next: String?) {
        guard old != next else { return }
        parked[old] = (chat, references, folderReferences)
        let saved = parked.removeValue(forKey: next)
        chat = saved?.text ?? ""
        references = saved?.files ?? []
        folderReferences = saved?.folders ?? []
        picker.stop(clear: true)
    }

    func revoke(_ folders: Set<String>, current: String?) {
        for folder in folders { parked[folder] = nil }
        guard let current, folders.contains(current) else { return }
        chat = ""
        references = []
        picker.stop(clear: true)
    }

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
            let replaced = old.isPersonalHost && old.registration != computer?.registration
            if old.isPersonalHost && (replaced || computer?.status.isUp != true || computer?.paused == true) {
                navigator.stopAgentPicker(on: old.id, clear: true)
                navigator.tookOver.remove(old.id)
                screens.removeValue(forKey: old.id)?.close()
            }
            let removed = computer == nil || replaced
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

    func discardUnsentChat(_ id: String) {
        closeChat(id)
        directory.removeChats { $0.id == id }
        recomputePresence()
    }

    func refreshPersonal() { (backend as? any PersonalHistory)?.refreshPersonal() }

    /// Retry an empty cloud directory on entry, without waking the computer or duplicating a pending read.
    func loadMissingCloudHistory(on computer: Computer) {
        guard computer.isCloud, syncsRemoteHistory, signedIn, !signingOut,
              directory.chats(on: computer.id).isEmpty, !directory.loadingSessions.contains(computer.id) else { return }
        backend.directory.loadSessions(computerId: computer.id)
    }

    /// Only the visible Chats page contacts this personal Host. Check the grant on both sides of the read.
    func loadPersonalChats(_ computer: Computer, folder: String) async throws {
        try Task.checkCancellation()
        guard let service = backend as? any PersonalHistory, signedIn, !signingOut, computer.isPersonalHost,
              computer.canSend(in: folder), let live = directory.computer(computer.id),
              live.registration == computer.registration, live.canSend(in: folder) else { throw ServiceUnavailable() }
        let draft = navigator.draft(for: computer.id)
        let page = try await service.personalHistory(computer: computer.id, folder: folder)
        guard !Task.isCancelled, signedIn, !signingOut, let current = directory.computer(computer.id),
              current.registration == computer.registration, current.canSend(in: folder),
              navigator.draft(for: computer.id) === draft else { return }
        let existing = directory.allChats
        let scoped = existing.filter { $0.c == computer.id && $0.f == folder }
        var seen = Set<String>()
        var merged: [ChatModel] = []
        var membership: [String: (id: String, name: String, rank: Int, position: Int)] = [:]
        for (rank, project) in page.projects.enumerated() {
            for (position, session) in project.sessions.enumerated() {
                membership[session] = (project.id, project.name, rank, position)
            }
        }
        let primary = Set(page.rows.map(\.id))
        for row in page.rows + page.historyOnly where row.computerId == computer.id && seen.insert(row.id).inserted {
            let key = "\(computer.id):\(folder):\(row.id)"
            let chat = scoped.first { $0.sessionId == row.id } ?? ChatModel(
                id: key, c: computer.id, f: folder, a: row.agentId, t: row.title, tm: "",
                st: row.summaryState, sessionId: row.id
            )
            chat.hostProject = membership[row.id]
            chat.historyOnly = !primary.contains(row.id)
            chat.update(fromSession: row, isOpen: open[chat.id] != nil, computerName: computer.name)
            merged.append(chat)
        }
        let keep = existing.filter { chat in
            guard chat.c == computer.id, chat.f == folder, let sid = chat.sessionId else { return true }
            return !seen.contains(sid) && (open[chat.id] != nil || !page.complete)
        }
        directory.setChats((keep + merged).sorted { ($0.updated ?? .distantFuture) > ($1.updated ?? .distantFuture) })
        recomputePresence()
    }
}
