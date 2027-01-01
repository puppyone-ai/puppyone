import Foundation
import Observation

/// One visible read on the main actor. Replacing the selection ends a
/// request even if cancellation arrives after the native worker finishes.
@MainActor @Observable
final class PageRead<Key: Equatable, Value: Sendable> {
    private(set) var key: Key?
    private(set) var value: Value?
    private(set) var problem: String?
    private(set) var loading = false
    @ObservationIgnored private var task: Task<Void, Never>?

    deinit { task?.cancel() }

    @discardableResult
    func load(_ selection: Key?, more: Bool = false,
              fetch: @escaping @MainActor (Key) async throws -> Value) -> Task<Void, Never>? {
        if selection != key { clear() }
        guard let selection, !loading, !more || value != nil else { return nil }
        key = selection
        loading = true
        problem = nil
        let request = Task { [weak self] in
            defer {
                if !Task.isCancelled {
                    self?.task = nil
                    self?.loading = false
                }
            }
            do {
                try Task.checkCancellation()
                let next = try await fetch(selection)
                try Task.checkCancellation()
                self?.value = next
            } catch {
                guard !Task.isCancelled else { return }
                self?.problem = (error as? MobileError)?.text ?? error.localizedDescription
            }
        }
        task = request
        return request
    }

    func clear() {
        task?.cancel()
        task = nil
        loading = false
        problem = nil
        key = nil
        value = nil
    }
}
