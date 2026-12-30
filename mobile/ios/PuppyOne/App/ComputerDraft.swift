import Foundation
import Observation

/// A draft belongs to one computer, even while the tab that renders it is absent.
@MainActor @Observable
final class ComputerDraft {
    let picker = ServerAgentPicker()
    var folder: String?
    var chat = ""
    var references: [String] = [] {
        didSet { folderReferences.formIntersection(references) }
    }
    var folderReferences: Set<String> = []
    private var parked: [String?: (text: String, files: [String], folders: Set<String>)] = [:]
    var instruction = ""
    var recipient: String?
    var feedback: String?
    var queuedChat: String?

    /// Never transfer unsent text or file references to another grant.
    func selectFolder(_ next: String?, on computer: Computer) {
        let old = computer.validFolder(folder)
        folder = next
        switchFolder(from: old, to: next)
    }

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
        guard !text.isEmpty, draft === workspaces[cid]?.chats.draft else { return }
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
            let replaced = old.target != computer?.target || old.registration != computer?.registration
            if old.isPersonalComputer && (replaced || computer?.status.isUp != true || computer?.paused == true) {
                workspaces[old.id]?.chats.draft.picker.stop(clear: true)
                workspaces[old.id]?.closeScreen()
            }
            let removed = computer == nil || replaced
            let expiredReads = old.readAdmissions.keys.filter { old.readAdmissions[$0] != computer?.readAdmissions[$0] }
            let expiredAgents = old.agentAdmissions.keys.filter { old.agentAdmissions[$0] != computer?.agentAdmissions[$0] }
            let removedPaths = Set(old.folderLabels.keys).subtracting(computer?.folderLabels.keys.map { $0 } ?? []).union(expiredReads)
            let removedGrants = Set(old.folders).subtracting(computer?.folders ?? []).union(expiredAgents)
            guard removed || (old.isPersonalComputer && (!removedPaths.isEmpty || !removedGrants.isEmpty)) else { continue }
            let invalid = Set(directory.chats(on: old.id).filter { chat in
                removed || chat.f.map(removedGrants.contains) == true
            }.map(\.id))
            for chat in directory.chats(on: old.id) where invalid.contains(chat.id) {
                workspaces[old.id]?.chats.invalidate(chat.id)
                navigator.removeChatRoutes(chat.id)
            }
            directory.removeChats { invalid.contains($0.id) }
            if !removed {
                workspaces[old.id]?.revoke(on: old, paths: removedPaths, agents: removedGrants)
                navigator.revokeFolders(on: old, paths: removedPaths, agents: removedGrants)
                continue
            }
            navigator.removeComputerRoutes(old.id)
            removeWorkspace(old.id)
            computerAgents[old.id] = nil
        }
    }

    func discardUnsentChat(_ id: String) {
        chats(for: id)?.invalidate(id)
        directory.removeChats { $0.id == id }
        recomputePresence()
    }

    /// The Host can deny one grant before the account catalog catches up.
    /// Invalidate only saved views from that grant, not drafts or other folders.
    func forgetDirectoryChats(on cid: String, folder: String) {
        guard let computer = directory.computer(cid), computer.isPersonalComputer else { return }
        applyDirectory(on: computer, rows: [], status: .denied, folder: folder)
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
        guard let service = backend as? any PersonalHistory, signedIn, !signingOut, computer.isPersonalComputer,
              computer.canSend(in: folder), let live = directory.computer(computer.id),
              let admission = computer.chatAdmission(in: folder),
              live.target == computer.target, live.registration == computer.registration,
              live.chatAdmission(in: folder) == admission, live.canSend(in: folder) else { throw ServiceUnavailable() }
        let chats = workspace(computer.id).chats
        let request = chats.beginHistoryRead(folder)
        defer { chats.endHistoryRead(request, folder: folder) }
        func currentGrant() -> Computer? {
            guard !Task.isCancelled, signedIn, !signingOut, let current = directory.computer(computer.id),
                  chats.ownsHistoryRead(request, folder: folder),
                  current.target == computer.target, current.registration == computer.registration,
                  current.chatAdmission(in: folder) == admission, current.canSend(in: folder),
                  workspaces[computer.id]?.chats === chats else { return nil }
            return current
        }
        do {
            let page = try await service.personalHistory(computer: computer.id, folder: folder)
            guard let current = currentGrant() else { return }
            applyDirectory(on: current, rows: page.rows + page.historyOnly,
                           status: page.complete ? .complete : .partial, folder: folder,
                           projects: page.projects, primaryCount: page.rows.count)
        } catch {
            guard currentGrant() != nil else { return }
            if case MobileError.DirectoryDenied = error {
                forgetDirectoryChats(on: computer.id, folder: folder)
            }
            throw error
        }
    }
}
