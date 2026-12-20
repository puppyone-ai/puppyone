import Foundation

/// A timer belongs to the working copy, not the view. Only cancel sleeps,
/// never a submission that may already have reached the computer.
@MainActor
final class FileAutosave {
    var reopen: (@MainActor () async throws -> FileWriter)?
    var onSettled: ((FileSession) -> Void)?
    private var timer: Task<Void, Never>?
    private var deadline: ContinuousClock.Instant?
    private var failures = 0

    func changed(_ session: FileSession) {
        deadline = .now.advanced(by: .milliseconds(800))
        if !session.uncertain { resume(session) }
    }

    func expedite(_ session: FileSession) {
        deadline = .now
        resume(session, immediately: true)
    }

    func resume(_ session: FileSession, immediately: Bool = false) {
        timer?.cancel()
        timer = nil
        guard session.editing, !session.revoked, session.conflict == nil,
              !session.saving, !session.busy else { return }
        if !session.hasPendingChanges {
            failures = 0
            deadline = nil
            if !session.composing { onSettled?(session) }
            return
        }
        let when: ContinuousClock.Instant
        if session.uncertain {
            guard reopen != nil else { return }
            let delay = min(60, 2 << min(5, failures))
            if !immediately { failures += 1 }
            when = .now.advanced(by: .seconds(immediately ? 0 : delay))
        } else {
            guard !session.composing else { return }
            when = deadline ?? .now
        }
        timer = Task { [weak session, weak self] in
            do { try await Task.sleep(until: when, clock: .continuous) } catch { return }
            guard let self, let session, !Task.isCancelled else { return }
            timer = nil
            if session.uncertain, let reopen {
                await session.reconcile(reopen)
            } else {
                await session.save()
            }
        }
    }

    func cancel() {
        timer?.cancel()
        timer = nil
        deadline = nil
        failures = 0
    }
}
