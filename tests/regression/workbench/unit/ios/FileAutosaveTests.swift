import Foundation
import XCTest
@testable import PuppyOne

@MainActor
final class FileAutosaveTests: XCTestCase {
    private func fixture() async throws -> (FileRegistry, FileSession) {
        let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        addTeardownBlock { try? FileManager.default.removeItem(at: root) }
        let registry = FileRegistry(drafts: DraftStore(root: root))
        let key = FileIdentity(account: "tests", computer: "c", registration: nil, path: ["notes.md"])
        let session = registry.session(key)
        try await session.load { preview() }
        return (registry, session)
    }

    private func preview() -> MobileFilePreview {
        MobileFilePreview(content: .text(text: "original", kind: "markdown", language: nil),
                          editor: .markdown, maxBytes: 4096, readOnlyReason: nil)
    }

    private func waitFor(_ condition: () -> Bool, line: UInt = #line) async throws {
        for _ in 0..<200 {
            if condition() { return }
            try await Task.sleep(for: .milliseconds(25))
        }
        XCTAssertTrue(condition(), line: line)
    }

    func testQuietPeriodCoalescesAndPreservesCaretAndUndo() async throws {
        let (_, s) = try await fixture()
        var writes = [String]()
        await s.start {
            FileWriter(base: "original", maxBytes: 4096) { _, value in
                writes.append(value)
                return .saved(text: value)
            }
        }
        s.change("早")
        s.change("早上")
        let cursor = NSRange(location: 3, length: 0)
        s.change("早上好", selection: cursor)
        let serial = s.serial
        XCTAssertEqual(writes, [])
        try await waitFor { !s.hasPendingChanges }
        XCTAssertEqual(writes, ["早上好"])
        XCTAssertNil(try s.drafts.read(s.id))
        XCTAssertEqual(s.selection, cursor)
        XCTAssertEqual(s.serial, serial)
        XCTAssertTrue(s.canUndo)
        s.undo()
        s.checkpoint()
        try await waitFor { !s.hasPendingChanges }
        XCTAssertEqual(writes, ["早上好", "早上"])
        XCTAssertTrue(s.canRedo)
    }

    func testDesktopRefreshCannotReplaceCompositionDirtyTextOrACompletedNewerSave() async throws {
        let (_, s) = try await fixture()
        let next = FileWriter(base: "desktop", maxBytes: 4096) { _, _ in
            XCTFail("Unexpected replacement writer")
            throw CancellationError()
        }
        await s.start {
            FileWriter(base: "original", maxBytes: 4096) { _, text in .saved(text: text) }
        }
        s.composing = true
        let marked = try await s.refresh {
            XCTFail("Do not fetch while composing")
            return .writable(next)
        }
        XCTAssertFalse(marked)
        s.composing = false
        let late = try await s.refresh {
            s.change("手机")
            let dirty = try await s.refresh { .writable(next) }
            XCTAssertFalse(dirty)
            await s.save()
            return .writable(next)
        }
        XCTAssertFalse(late)
        XCTAssertEqual(s.source, "手机")
        XCTAssertFalse(s.hasPendingChanges)
        let revoked = try await s.refresh {
            s.revoke()
            return .writable(next)
        }
        XCTAssertFalse(revoked)
        XCTAssertTrue(s.source.isEmpty)
    }

    func testDesktopRefreshUpdatesTableRevisionAndReadOnlyAccessWithoutSaving() async throws {
        let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let key = FileIdentity(account: "tests", computer: "c", registration: nil, path: ["table.csv"])
        let s = FileSession(key, drafts: DraftStore(root: root))
        try await s.load {
            MobileFilePreview(content: .text(text: "a,b", kind: "csv", language: nil), editor: .csv, maxBytes: 4096, readOnlyReason: nil)
        }
        var saved = [String]()
        await s.start {
            FileWriter(base: "a,b", maxBytes: 4096) { _, _ in
                XCTFail("Stale writer")
                throw CancellationError()
            }
        }
        let refreshed = try await s.refresh {
            .writable(FileWriter(base: "a,电脑", maxBytes: 4096) { base, next in
                XCTAssertEqual(base, "a,电脑")
                saved.append(next)
                return .saved(text: next)
            })
        }
        XCTAssertTrue(refreshed)
        XCTAssertEqual(s.table?.value(0, 1), "电脑")
        XCTAssertFalse(s.canUndo)
        XCTAssertTrue(saved.isEmpty)
        s.change("a,手机")
        await s.save()
        XCTAssertEqual(saved, ["a,手机"])
        let locked = try await s.refresh {
            .readOnly(MobileFilePreview(content: .text(text: "a,锁定", kind: "csv", language: nil),
                                        editor: .csv, maxBytes: 4096, readOnlyReason: "Read only"))
        }
        XCTAssertTrue(locked)
        XCTAssertEqual(s.table?.value(0, 1), "锁定")
        XCTAssertFalse(s.editing)
        XCTAssertFalse(s.canEdit)
        XCTAssertFalse(s.canUndo)
    }

    func testLeaveDuringWriteDrainsLatestInputAndReleasesSession() async throws {
        let (registry, s) = try await fixture()
        var writes = [String]()
        var inside = false
        await s.start {
            FileWriter(base: "original", maxBytes: 4096) { [weak s] base, value in
                XCTAssertFalse(inside)
                inside = true
                defer { inside = false }
                XCTAssertEqual(base, writes.last ?? "original")
                writes.append(value)
                if writes.count == 1, let s {
                    s.change("intermediate")
                    s.change("latest")
                    registry.leave(s)
                    XCTAssertEqual(try s.drafts.read(s.id)?.source, "latest")
                    try await Task.sleep(for: .milliseconds(80))
                }
                return .saved(text: value)
            }
        }
        s.change("first")
        s.checkpoint()
        try await waitFor { !s.hasPendingChanges }
        XCTAssertEqual(writes, ["first", "latest"])
        XCTAssertNil(try s.drafts.read(s.id))
        XCTAssertFalse(registry.session(s.id) === s)
    }

    func testLostReceiptConfirmsBeforeRetryAndNeverOverwritesRemoteChange() async throws {
        for remote in ["original", "phone", "desktop"] {
            let (_, s) = try await fixture()
            var resubmitted = 0
            await s.start { FileWriter(base: "original", maxBytes: 4096) { _, _ in throw URLError(.timedOut) } }
            s.autosave.reopen = {
                FileWriter(base: remote, maxBytes: 4096) { base, value in
                    XCTAssertEqual(base, "original")
                    resubmitted += 1
                    return .saved(text: value)
                }
            }
            s.change("phone")
            s.checkpoint()
            try await waitFor { s.uncertain }
            XCTAssertNotNil(try s.drafts.read(s.id)?.pending)
            s.autosave.expedite(s)
            try await waitFor { s.conflict != nil || !s.hasPendingChanges }
            XCTAssertEqual(resubmitted, remote == "original" ? 1 : 0)
            XCTAssertEqual(s.conflict, remote == "desktop" ? "desktop" : nil)
            XCTAssertEqual(try s.drafts.read(s.id)?.source, remote == "desktop" ? "phone" : nil)
        }
    }

    func testOfflineEditsRetryWithoutAViewOrManualAction() async throws {
        let (registry, s) = try await fixture()
        var writes = [String]()
        await s.start { FileWriter(base: "original", maxBytes: 4096) { _, _ in throw URLError(.notConnectedToInternet) } }
        s.autosave.reopen = {
            FileWriter(base: "original", maxBytes: 4096) { _, value in
                writes.append(value)
                return .saved(text: value)
            }
        }
        s.change("offline")
        registry.leave(s)
        try await waitFor { s.uncertain }
        XCTAssertEqual(try s.drafts.read(s.id)?.source, "offline")
        try await waitFor { !s.hasPendingChanges }
        XCTAssertEqual(writes, ["offline"])
        XCTAssertFalse(registry.session(s.id) === s)
    }

    func testCompositionAndRevocationPreventPendingWrites() async throws {
        let (_, s) = try await fixture()
        var writes = 0
        await s.start {
            FileWriter(base: "original", maxBytes: 4096) { _, value in
                writes += 1
                return .saved(text: value)
            }
        }
        s.change("已经确认")
        s.composing = true
        s.checkpoint()
        try await Task.sleep(for: .milliseconds(100))
        XCTAssertEqual(writes, 0)
        XCTAssertEqual(try s.drafts.read(s.id)?.source, "已经确认")
        s.composing = false
        s.checkpoint()
        s.revoke()
        try await Task.sleep(for: .milliseconds(100))
        XCTAssertEqual(writes, 0)
        XCTAssertNil(try s.drafts.read(s.id))
    }

    func testManualDraftFromEarlierVersionRequiresExplicitRecovery() async throws {
        let (_, s) = try await fixture()
        let old = FileDraft(version: 1, identity: s.id, base: FileIdentity.digest("original"), pending: nil,
                            source: "private draft", format: s.format, serial: 1, date: Date(), cursor: 0)
        try s.drafts.write(old)
        try await s.load { preview() }
        XCTAssertTrue(s.recoverable)
        XCTAssertFalse(s.needsWriter)
        await s.start {
            XCTFail("Do not upload a previous manual draft")
            throw URLError(.cancelled)
        }
        XCTAssertEqual(s.source, "original")
        XCTAssertEqual(try s.drafts.read(s.id)?.source, "private draft")
    }
}
