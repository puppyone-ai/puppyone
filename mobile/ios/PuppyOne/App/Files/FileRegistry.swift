import Foundation
import CoreGraphics

/// Process-local admissions rotate on revocation. Persistent draft keys
/// stay independent of those admissions so a restart can recover a draft.
struct FileGrant: Equatable {
    let read: String
    let write: String?
}

/// Keep active edits and at most one clean preview when Files is parked.
/// Positions outlive clean sessions. Keys include registration, grant and account.
@MainActor
final class FileRegistry {
    private var sessions: [FileIdentity: FileSession] = [:]
    private var parked: FileIdentity?
    private var positions: [FileIdentity: CGPoint] = [:]
    private var known: [Bool: [String: FileGrant]] = [:]
    private var loaded = Set<Bool>()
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

    func reconcile(account: String, personal: Bool, grants: [String: FileGrant], complete: Bool = true) {
        if let previous = self.account, previous != account { clear() }
        self.account = account
        let previous = known[personal] ?? [:]
        let current = complete ? grants : previous.merging(grants) { _, new in new }
        let firstComplete = complete && loaded.insert(personal).inserted
        guard firstComplete || previous != current else { return }
        known[personal] = current

        let prefix = personal ? "device-" : "cloud-"
        func expired(_ volume: String) -> Bool {
            if let old = previous[volume], let next = current[volume] { return old != next }
            return complete && current[volume] == nil
        }
        for (key, session) in sessions where key.volume.hasPrefix(prefix) {
            let grant = current[key.volume]
            if expired(key.volume) || (grant != nil && grant?.write == nil && (session.canEdit || session.editing)) {
                session.revoke()
                if parked == key { parked = nil }
                sessions[key] = nil
            }
        }
        positions = positions.filter { !$0.key.volume.hasPrefix(prefix) || !expired($0.key.volume) }
        // A partial response can rotate a known grant, but cannot infer
        // revocation from absence or discard unknown drafts during startup.
        if complete {
            let writable = Set(current.compactMap { volume, grant in
                grant.write != nil && !expired(volume) ? volume : nil
            })
            drafts.prune(account: account, personal: personal, keeping: writable)
        } else {
            let changed = Set(grants.keys.filter { expired($0) || grants[$0]?.write == nil })
            if !changed.isEmpty { drafts.remove(account: account, volumes: changed) }
        }
    }

    func clear() {
        for session in sessions.values { session.revoke() }
        sessions.removeAll()
        parked = nil
        known.removeAll()
        loaded.removeAll()
        positions.removeAll()
        account = nil
        drafts.clear()
    }
}
