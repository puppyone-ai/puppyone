import Foundation

/// Coalesces repeated triggers for the same key within `window` into a single execution
/// at the end of the window, without starving continuous streams.
@MainActor
final class Coalescer<Key: Hashable & Sendable> {
    let window: Duration
    private let action: @MainActor (Key) -> Void
    private var pending: [Key: Task<Void, Never>] = [:]

    init(window: Duration = .milliseconds(50), action: @escaping @MainActor (Key) -> Void) {
        self.window = window
        self.action = action
    }

    func schedule(_ key: Key) {
        guard pending[key] == nil else { return }
        let delay = window
        pending[key] = Task { @MainActor [weak self] in
            try? await Task.sleep(for: delay)
            guard !Task.isCancelled, let self else { return }
            self.pending[key] = nil
            self.action(key)
        }
    }

    func cancel(_ key: Key) {
        pending.removeValue(forKey: key)?.cancel()
    }

    func cancelAll() {
        for task in pending.values { task.cancel() }
        pending.removeAll()
    }
}
