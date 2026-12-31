import Foundation
import Observation

/// A form holds one explicit destination. A refresh can withdraw it, never
/// replace it with the last remaining organization. Rust owns retry identity.
@MainActor @Observable
final class ComputerCreation {
    struct Submission {
        let intent: CreationIntent
        let revision: UInt64
        var operation: String { intent.operation }
    }

    struct Failure {
        let message: String
        let problem: CreationProblem?

        init(_ error: Error) {
            if let mobile = error as? MobileError {
                message = mobile.text
                if case .Creation(let kind, _) = mobile { problem = kind }
                else { problem = nil }
            } else {
                problem = nil
                message = error.localizedDescription
            }
        }
    }

    private(set) var selected: String?
    private(set) var held: CreationIntent?
    private(set) var submitting: Submission?
    private(set) var failure: Failure?
    var full: Bool { failure?.problem == .projectLimitReached }

    func destinations(in store: AppStore) -> CreationOptions {
        creationOptions(spaces: store.directory.spaces, selectedId: selected)
    }

    func select(_ id: String) {
        guard submitting == nil, selected != id else { return }
        selected = id
        held = nil
        failure = nil
    }

    func directoryChanged(removedComputer: Bool, selectionAvailable: Bool) {
        guard submitting == nil else { return }
        if !selectionAvailable || (full && removedComputer) {
            // Clearing the label never submits or changes a pending operation.
            failure = nil
        }
    }

    func begin(in store: AppStore, name: String, shape: String, color: String) {
        guard submitting == nil, !full, store.capabilities.createComputer,
              store.signedIn, !store.signingOut else { return }
        if store.requiresCreationOrganization {
            guard let destination = destinations(in: store).selected else { return }
            selected = destination.id
        }
        let intent = prepareCloudCreation(previous: held, organizationId: selected,
                                          name: name, shape: shape, color: color)
        held = intent
        failure = nil
        submitting = Submission(intent: intent, revision: store.navigator.beginCreation(intent.operation))
    }

    private func current(_ submission: Submission, _ store: AppStore) -> Bool {
        !Task.isCancelled && store.signedIn && !store.signingOut &&
        submitting?.operation == submission.operation &&
        store.navigator.ownsCreation(submission.operation, revision: submission.revision) &&
        (!store.requiresCreationOrganization ||
            destinations(in: store).selected?.id == submission.intent.organizationId)
    }

    func submit(_ submission: Submission, in store: AppStore) async -> String? {
        guard current(submission, store) else { return nil }
        do {
            let id = try await store.createComputer(submission.intent)
            guard current(submission, store) else { return nil }
            return id
        } catch {
            if current(submission, store) { failure = Failure(error) }
            return nil
        }
    }

    func finish(_ submission: Submission, computerId: String?, in store: AppStore) {
        guard submitting?.operation == submission.operation else { return }
        if let id = computerId, current(submission, store), store.directory.computer(id) != nil {
            store.navigator.finishCreation(id, operation: submission.operation, revision: submission.revision)
        }
        if computerId != nil { held = nil }
        submitting = nil
    }
}
