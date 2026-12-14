/// Per-key single-flight bookkeeping for snapshot reads.
///
/// At most one read runs per key. Triggers that arrive while it runs collapse into exactly one
/// follow-up read, which starts after the running one finishes. A chat therefore never has two
/// bridge reads in flight, and a burst of change events costs at most two reads.
struct SingleFlight<Key: Hashable> {
    private var running: Set<Key> = []
    private var again: Set<Key> = []

    /// Returns true when the caller should start a read now. When a read for `key` is already
    /// running, remembers that one more read is needed and returns false.
    mutating func start(_ key: Key) -> Bool {
        if running.contains(key) {
            again.insert(key)
            return false
        }
        running.insert(key)
        return true
    }

    /// Call when a read finishes. Returns true when the caller should read once more.
    mutating func finish(_ key: Key) -> Bool {
        if again.remove(key) != nil {
            return true
        }
        running.remove(key)
        return false
    }

    /// Forgets a pending follow-up read. A running read still finishes; its result is discarded by
    /// `SnapshotGate`.
    mutating func dropPending(_ key: Key) {
        again.remove(key)
    }

    mutating func dropAllPending() {
        again.removeAll()
    }

    func isRunning(_ key: Key) -> Bool {
        running.contains(key)
    }
}
