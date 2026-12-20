import Foundation
import CoreGraphics

/// Strong only while the file is being viewed or an edit is active.
/// Positions outlive clean sessions. Keys include registration, grant and account.
@MainActor
final class FileRegistry {
    private var sessions: [FileIdentity: FileSession] = [:]
    private var positions: [FileIdentity: CGPoint] = [:]
    private var known: [Bool: Set<String>] = [:]
    private var account: String?
    private let drafts: DraftStore

    init(drafts: DraftStore = DraftStore()) {
        self.drafts = drafts
    }

    func session(_ key: FileIdentity) -> FileSession {
        if let active = sessions[key] {
            active.autosave.onSettled = nil
            return active
        }
        let next = FileSession(key, drafts: drafts)
        next.offset = positions[key] ?? .zero
        sessions[key] = next
        return next
    }

    func leave(_ session: FileSession) {
        guard sessions[session.id] === session else { return }
        positions[session.id] = session.offset
        session.autosave.onSettled = { [weak self] finished in
            guard let self, sessions[finished.id] === finished else { return }
            sessions[finished.id] = nil
        }
        session.checkpoint()
        if !session.hasPendingChanges && !session.composing { sessions[session.id] = nil }
    }

    func reconcile(account: String, personal: Bool, readable: Set<String>, writable: Set<String>) {
        if let previous = self.account, previous != account { clear() }
        self.account = account
        for (key, session) in sessions where key.volume.hasPrefix(personal ? "device-" : "cloud-") {
            if !readable.contains(key.volume) || (!writable.contains(key.volume) && (session.canEdit || session.editing)) {
                session.revoke()
                sessions[key] = nil
                positions[key] = nil
            }
        }
        guard known[personal] != writable else { return }
        known[personal] = writable
        drafts.prune(account: account, personal: personal, keeping: writable)
    }

    func clear() {
        for session in sessions.values { session.revoke() }
        sessions.removeAll()
        known.removeAll()
        positions.removeAll()
        account = nil
        drafts.clear()
    }
}
