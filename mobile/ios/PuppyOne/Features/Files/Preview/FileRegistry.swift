import Foundation
import CoreGraphics

/// Keep active edits and at most one clean preview when Files is parked.
/// Positions outlive clean sessions. Keys include registration, grant and account.
@MainActor
final class FileRegistry {
    private var sessions: [FileIdentity: FileSession] = [:]
    private var parked: FileIdentity?
    private var positions: [FileIdentity: CGPoint] = [:]
    private var known: [Bool: Set<String>] = [:]
    private var account: String?
    private let drafts: DraftStore

    init(drafts: DraftStore = DraftStore()) {
        self.drafts = drafts
    }

    func cached(_ key: FileIdentity) -> FileSession? {
        guard let session = sessions[key], !session.revoked, session.content != nil else { return nil }
        return session
    }

    func releasePreview() {
        guard let key = parked else { return }
        parked = nil
        if let old = sessions[key], !old.hasPendingChanges, !old.composing {
            sessions[key] = nil
        }
    }

    func session(_ key: FileIdentity) -> FileSession {
        if key == parked { parked = nil } else { releasePreview() }
        if let active = sessions[key] {
            active.autosave.onSettled = nil
            return active
        }
        let next = FileSession(key, drafts: drafts)
        next.offset = positions[key] ?? .zero
        sessions[key] = next
        return next
    }

    func leave(_ session: FileSession, switchingTabs: Bool = false) {
        guard sessions[session.id] === session else { return }
        positions[session.id] = session.offset
        if switchingTabs, !session.revoked, session.content?.fitsTabCache == true {
            if parked != session.id { releasePreview() }
            parked = session.id
        }
        session.autosave.onSettled = { [weak self] finished in
            guard let self, sessions[finished.id] === finished, parked != finished.id else { return }
            sessions[finished.id] = nil
        }
        session.checkpoint()
        if parked != session.id, !session.hasPendingChanges, !session.composing { sessions[session.id] = nil }
    }

    func reconcile(account: String, personal: Bool, readable: Set<String>, writable: Set<String>) {
        if let previous = self.account, previous != account { clear() }
        self.account = account
        for (key, session) in sessions where key.volume.hasPrefix(personal ? "device-" : "cloud-") {
            if !readable.contains(key.volume) || (!writable.contains(key.volume) && (session.canEdit || session.editing)) {
                session.revoke()
                if parked == key { parked = nil }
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
        parked = nil
        known.removeAll()
        positions.removeAll()
        account = nil
        drafts.clear()
    }
}
