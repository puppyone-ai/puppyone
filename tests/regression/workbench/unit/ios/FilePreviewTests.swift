import XCTest
@testable import PuppyOne

final class FileFormatTests: XCTestCase {
    func testOnlyTheTaskMarkerChanges() throws {
        let source = "# 今天 🐕\n\n- [ ] 测试 **粗体** 和 *斜体*\n- [X] 完成\n"
        let model = MarkdownDocument(source)
        XCTAssertTrue(model.safe)
        XCTAssertEqual(model.display, "今天 🐕\n\n☐ 测试 粗体 和 斜体\n☑ 完成\n")
        let start = (model.display as NSString).range(of: "☐").location
        XCTAssertEqual(model.task(at: start), source.replacingOccurrences(of: "[ ]", with: "[x]"))
        let range = (model.display as NSString).range(of: "粗体")
        XCTAssertEqual(model.replacing(range, with: "a"), source.replacingOccurrences(of: "粗体", with: "a"))
        XCTAssertEqual(model.replacing(range, with: ""), source.replacingOccurrences(of: "**粗体**", with: ""))
    }

    func testOpaqueBlocksAndCrossingSelection() throws {
        let body = "---\na: x\n---\n\n# 标题\n\n| a | b |\n|---|---|\n| x | y |\n\n$$x+y$$\n\n<div>hello</div>\n\n正文\n"
        let md = MarkdownDocument(body)
        XCTAssertTrue(md.safe)
        XCTAssertTrue(md.display.contains("a\tb"))
        let end = (md.display as NSString).range(of: "正文")
        XCTAssertEqual(md.replacing(end, with: "更新"), body.replacingOccurrences(of: "正文", with: "更新"))
        let title = (md.display as NSString).range(of: "标题")
        XCTAssertNil(md.replacing(NSUnionRange(title, end), with: "no"))
        XCTAssertNil(md.replacing((md.display as NSString).range(of: "x+y"), with: "z"))
        XCTAssertNil(md.replacing((md.display as NSString).range(of: "a: x"), with: "z"))
        XCTAssertFalse(MarkdownDocument("---\nid: 1\nopen").safe)
    }

    func testUTF16SelectionAndMarkedTextReplacement() {
        let before = "👩🏽‍💻 e\u{301} 🐕 香港"
        let after = "👩🏽‍💻 e\u{301} 🐕 你好"
        let change = VisibleEdit.between(before, after, proposed: nil)
        XCTAssertEqual(change.input, "你好")
        let model = MarkdownDocument("## " + before)
        XCTAssertEqual(model.replacing(change.range, with: change.input), "## " + after)
        XCTAssertNil(model.replacing(NSRange(location: 1, length: 1), with: "x"))
        XCTAssertNil(model.replacing(NSRange(location: 2, length: 0), with: "x"))
        XCTAssertNil(model.replacing(NSRange(location: 9, length: 1), with: "x"))
        let repeated = VisibleEdit.between("aa", "aaa", proposed: NSRange(location: 1, length: 0))
        XCTAssertEqual(repeated.range.location, 1)
        XCTAssertEqual(VisibleEdit.between("é", "e\u{301}", proposed: nil).input.utf8.count, 3)
    }

    func testFormattingKeepsLinkAndListSyntaxOutOfTheSelection() throws {
        let doc = MarkdownDocument("abc\nmore")
        let range = NSRange(location: 0, length: 3)
        XCTAssertEqual(doc.formatting(.heading, selection: range), "## abc\nmore")
        XCTAssertEqual(doc.formatting(.task, selection: range), "- [ ] abc\nmore")
        XCTAssertEqual(doc.formatting(.strong, selection: range), "**abc**\nmore")
        let link = try XCTUnwrap(doc.formatting(.link, selection: range, value: "https://example.org"))
        let linked = MarkdownDocument(link)
        XCTAssertEqual(linked.display, doc.display)
        XCTAssertEqual(linked.replacing(range, with: "中文"), "[中文](https://example.org)\nmore")
        XCTAssertNil(doc.formatting(.link, selection: range, value: "file:///private/tmp"))
        XCTAssertEqual(doc.replacing(NSRange(location: 2, length: 3), with: " "), "ab ore")
        let task = MarkdownDocument("- [x] a")
        XCTAssertEqual(task.replacing(NSRange(location: 3, length: 0), with: "\n"), "- [x] a\n- [ ] ")
    }

    func testDelimitedRoundTripAndOnlyTouchedCellChanges() throws {
        let raw = "\u{feff}00123,\"hello,world\",\"a\"\"b\"\r\n00456,\"two\r\nlines\",中文\r\n"
        let table = try XCTUnwrap(DelimitedFile(raw, tab: false))
        XCTAssertEqual(table.rows.count, 2)
        XCTAssertEqual(table.value(0, 0), "00123")
        XCTAssertEqual(table.value(0, 2), "a\"b")
        XCTAssertEqual(table.value(1, 1), "two\r\nlines")
        XCTAssertEqual(table.replacing(1, 2, with: "x,\"y"), raw.replacingOccurrences(of: "中文", with: "\"x,\"\"y\""))
        XCTAssertEqual(table.addingRow(), raw + ",,\r\n")
        XCTAssertEqual(DelimitedFile(table.addingColumn(), tab: false)?.columns, 4)
    }

    func testTSVRaggedAndMalformedRows() throws {
        let tsv = try XCTUnwrap(DelimitedFile("id\tvalue\n01", tab: true))
        XCTAssertEqual(tsv.replacing(1, 1, with: "a\tb"), "id\tvalue\n01\t\"a\tb\"")
        XCTAssertEqual(tsv.addingColumn(), "id\tvalue\t\n01\t\t")
        XCTAssertEqual(tsv.addingRow(), "id\tvalue\n01\n\t")
        XCTAssertNil(DelimitedFile("a,\"unfinished", tab: false))
        XCTAssertNil(DelimitedFile("a,\"x\"notAllowed", tab: false))
        XCTAssertNil(DelimitedFile(String(repeating: ",", count: 257), tab: false))
        XCTAssertEqual(DelimitedFile("", tab: false)?.replacing(0, 0, with: "a"), "a")
    }
}

@MainActor
final class FileSessionTests: XCTestCase {
    private func fixture() -> (FileRegistry, DraftStore, FileIdentity) {
        let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        addTeardownBlock { try? FileManager.default.removeItem(at: root) }
        let drafts = DraftStore(root: root)
        let id = FileIdentity(account: "test", computer: "d", registration: "one", path: ["grant", "a.md"])
        return (FileRegistry(drafts: drafts), drafts, id)
    }

    private func preview(_ text: String = "original") -> MobileFilePreview {
        MobileFilePreview(content: .text(text: text, kind: "markdown", language: nil), editor: .markdown, maxBytes: 4096, readOnlyReason: nil)
    }

    private func writer(_ base: String = "original") -> FileWriter {
        FileWriter(base: base, maxBytes: 4096) { _, text in .saved(text: text) }
    }

    func testInlineEditingAfterSaveUsesUpdatedDocumentAndReleasesCleanSession() async throws {
        let (registry, drafts, id) = fixture()
        let s = registry.session(id)
        try await s.load { preview() }
        XCTAssertTrue(s.needsWriter)
        var saved = ["original"]
        await s.start {
            FileWriter(base: "original", maxBytes: 4096) { base, text in
                XCTAssertEqual(saved.last, base)
                saved.append(text)
                return .saved(text: text)
            }
        }
        XCTAssertFalse(s.hasPendingChanges)
        XCTAssertFalse(s.needsWriter)
        XCTAssertEqual(saved, ["original"])
        for value in ["first", "second"] {
            s.change(value)
            XCTAssertTrue(s.hasPendingChanges)
            await s.save()
            XCTAssertTrue(s.editing)
            XCTAssertFalse(s.hasPendingChanges)
            XCTAssertFalse(s.canSave)
            XCTAssertNil(try drafts.read(id))
        }
        XCTAssertEqual(saved, ["original", "first", "second"])
        s.offset = CGPoint(x: 0, y: 154)
        registry.leave(s)
        let next = registry.session(id)
        XCTAssertFalse(next === s)
        XCTAssertEqual(next.offset.y, 154)
    }

    func testInlineWriterDenialKeepsPreviewAndCanRetry() async throws {
        let (registry, _, id) = fixture()
        let s = registry.session(id)
        try await s.load { preview() }
        await s.start { throw MobileError.Failed(reason: "Read only") }
        XCTAssertFalse(s.editing)
        XCTAssertFalse(s.hasPendingChanges)
        XCTAssertEqual(s.message, "Read only")
        s.change("blocked")
        XCTAssertEqual(s.source, "original")
        await s.start { writer("updated") }
        XCTAssertTrue(s.editing)
        XCTAssertFalse(s.needsWriter)
        XCTAssertEqual(s.source, "updated")
    }

    func testNoOpAndUndoRedoAndDiscard() async throws {
        let (registry, drafts, id) = fixture()
        let s = registry.session(id)
        try await s.load { preview() }
        await s.start { writer() }
        XCTAssertFalse(s.canSave)
        s.change("new")
        s.flush()
        XCTAssertEqual(try drafts.read(id)?.source, "new")
        s.undo()
        XCTAssertFalse(s.dirty)
        s.undo(true)
        XCTAssertEqual(s.source, "new")
        s.discard()
        XCTAssertNil(try drafts.read(id))
        XCTAssertEqual(s.source, "original")
        XCTAssertFalse(s.editing)
    }

    func testOnlyOneWriteAndContinueTypingWhileSaving() async throws {
        let (registry, drafts, id) = fixture()
        let s = registry.session(id)
        try await s.load { preview() }
        var writes = 0
        await s.start {
            FileWriter(base: "original", maxBytes: 4096) { [weak s] base, text in
                writes += 1
                XCTAssertEqual(base, writes == 1 ? "original" : "first")
                if writes == 1 {
                    s?.change("second")
                    await s?.save()
                }
                return .saved(text: text)
            }
        }
        s.change("first")
        await s.save()
        XCTAssertEqual(writes, 1)
        XCTAssertEqual(try drafts.read(id)?.source, "second")
        XCTAssertTrue(s.canSave)
        await s.save()
        XCTAssertTrue(s.editing)
        XCTAssertFalse(s.hasPendingChanges)
        XCTAssertNil(try drafts.read(id))
        XCTAssertEqual(writes, 2)
    }

    func testSaveConflictDoesNotRebaseOrDeleteDraft() async throws {
        let (registry, drafts, id) = fixture()
        let s = registry.session(id)
        try await s.load { preview() }
        await s.start { FileWriter(base: "original", maxBytes: 4096) { _, _ in .conflict(current: "desktop") } }
        s.change("phone")
        await s.save()
        XCTAssertEqual(s.conflict, "desktop")
        XCTAssertFalse(s.canSave)
        XCTAssertEqual(try drafts.read(id)?.source, "phone")
        s.discard()
        XCTAssertEqual(s.source, "desktop")
        XCTAssertNil(try drafts.read(id))
    }

    func testInterruptedSaveChecksReceiptAndNeverReplays() async throws {
        for current in ["original", "phone", "other"] {
            let (registry, drafts, id) = fixture()
            let s = registry.session(id)
            try await s.load { preview() }
            await s.start { FileWriter(base: "original", maxBytes: 4096) { _, _ in throw URLError(.networkConnectionLost) } }
            s.change("phone")
            await s.save()
            XCTAssertTrue(s.uncertain)
            XCTAssertNotNil(try drafts.read(id)?.pending)
            await s.reconcile { writer(current) }
            XCTAssertEqual(s.canSave, current == "original")
            XCTAssertTrue(s.editing)
            XCTAssertEqual(s.hasPendingChanges, current != "phone")
            XCTAssertEqual(s.conflict, current == "other" ? current : nil)
        }
    }

    func testReopenAfterBackgroundRestoresOnlyMatchingFile() async throws {
        let (registry, drafts, id) = fixture()
        let first = registry.session(id)
        try await first.load { preview() }
        await first.start { writer() }
        first.change("phone")
        registry.leave(first)
        XCTAssertTrue(registry.session(id) === first)
        let other = FileIdentity(account: "else", computer: "d", registration: "one", path: ["grant", "a.md"])
        XCTAssertNil(try drafts.read(other))
        let fresh = FileSession(id, drafts: drafts)
        try await fresh.load { preview("desktop") }
        XCTAssertFalse(fresh.recoverable)
        await fresh.start { writer("desktop") }
        XCTAssertEqual(fresh.conflict, "desktop")
        XCTAssertEqual(fresh.source, "phone")
        XCTAssertFalse(fresh.canSave)
    }

    func testScopeRevocationInvalidatesSessionAndPurgesClosedDrafts() async throws {
        let (registry, drafts, id) = fixture()
        let s = registry.session(id)
        try await s.load { preview() }
        await s.start { writer() }
        s.change("private")
        s.flush()
        registry.reconcile(account: "test", personal: true, grants: [id.volume: FileGrant(read: "r", write: "w")])
        XCTAssertTrue(s.canSave)
        registry.reconcile(account: "test", personal: true, grants: [id.volume: FileGrant(read: "r", write: nil)])
        s.flush()
        XCTAssertTrue(s.revoked)
        XCTAssertEqual(s.source, "")
        XCTAssertNil(try drafts.read(id))
        registry.clear()
        XCTAssertFalse(FileManager.default.fileExists(atPath: drafts.root.path))
    }

    func testReadOnlyAndCleanPosition() async throws {
        let (registry, _, id) = fixture()
        let s = registry.session(id)
        var readOnly = preview()
        readOnly.readOnlyReason = "Access"
        try await s.load { readOnly }
        await s.start {
            XCTFail("must not open a writer")
            return writer()
        }
        XCTAssertFalse(s.canEdit)
        s.offset = CGPoint(x: 0, y: 123)
        registry.leave(s)
        XCTAssertEqual(registry.session(id).offset.y, 123)
    }

    func testRegistrationReplacementCannotAdoptOldDraft() async throws {
        let (registry, drafts, key) = fixture()
        let old = registry.session(key)
        try await old.load { preview() }
        await old.start { writer() }
        old.change("sensitive")
        old.flush()
        let fresh = FileIdentity(account: "test", computer: "d", registration: "new", path: ["grant", "a.md"])
        XCTAssertNotEqual(key.volume, fresh.volume)
        registry.reconcile(account: "test", personal: true, grants: [fresh.volume: FileGrant(read: "r", write: "w")])
        XCTAssertTrue(old.revoked)
        XCTAssertNil(try drafts.read(key))
        XCTAssertNil(try drafts.read(fresh))
        let s = registry.session(fresh)
        try await s.load { preview() }
        await s.start { writer() }
        s.change("active")
        s.flush()
        registry.clear()
        XCTAssertTrue(s.revoked)
        XCTAssertNil(try drafts.read(fresh))
    }

    func testRotatedWriteAccessPurgesOnlyThatVolumeEvenOnAPartialPage() async throws {
        let (registry, drafts, id) = fixture()
        let other = FileIdentity(account: "test", computer: "d", registration: "one", path: ["other", "b.md"])
        let first = FileGrant(read: "read", write: "first")
        registry.reconcile(account: "test", personal: true, grants: [id.volume: first, other.volume: first])
        let s = registry.session(id)
        let active = registry.session(other)
        for row in [s, active] {
            try await row.load { preview() }
            await row.start { writer() }
            row.change("private")
            row.flush()
        }
        registry.reconcile(account: "test", personal: true, grants: [:], complete: false)
        XCTAssertTrue(s.canSave)
        registry.reconcile(account: "test", personal: true,
                           grants: [id.volume: FileGrant(read: "read", write: "second")], complete: false)
        XCTAssertTrue(s.revoked)
        XCTAssertNil(try drafts.read(id))
        XCTAssertFalse(active.revoked)
        XCTAssertEqual(try drafts.read(other)?.source, "private")
        XCTAssertFalse(registry.session(id) === s)
        registry.clear()
    }

    func testEditorUsesTheWritersUtf8BudgetAndDoesNotSubmitMarkedText() async throws {
        let (registry, _, id) = fixture()
        let s = registry.session(id)
        try await s.load { preview() }
        var saves = [String]()
        await s.start {
            FileWriter(base: "original", maxBytes: 8) { _, text in
                saves.append(text)
                return .saved(text: text)
            }
        }
        s.composing = true
        s.change("🐕")
        await s.save()
        XCTAssertEqual(s.source, "original")
        s.composing = false
        for invalid in ["🐕🐕!", "bad\0", "bad\r"] { s.change(invalid) }
        XCTAssertEqual(s.source, "original")
        s.change("🐕🐕")
        await s.save()
        XCTAssertEqual(saves, ["🐕🐕"])
        s.undo()
        XCTAssertEqual(s.source, "original")
        registry.clear()
    }

    func testShrinkingLimitAfterLostReceiptKeepsNewerInputUntilItFits() async throws {
        let (registry, drafts, id) = fixture()
        let s = registry.session(id)
        try await s.load { preview() }
        await s.start { FileWriter(base: "original", maxBytes: 64) { _, _ in throw URLError(.timedOut) } }
        s.change("ok")
        await s.save()
        s.change("🐕🐕🐕")
        var saved = [String]()
        await s.reconcile {
            FileWriter(base: "ok", maxBytes: 4) { base, text in
                XCTAssertEqual(base, "ok")
                saved.append(text)
                return .saved(text: text)
            }
        }
        XCTAssertFalse(s.uncertain)
        XCTAssertFalse(s.canSave)
        XCTAssertEqual(s.source, "🐕🐕🐕")
        XCTAssertEqual(try drafts.read(id)?.source, s.source)
        s.change("🐕🐕")
        await s.save()
        XCTAssertTrue(saved.isEmpty)
        XCTAssertFalse(s.canSave)
        s.change("🐕")
        XCTAssertTrue(s.canSave)
        await s.save()
        XCTAssertEqual(saved, ["🐕"])
        XCTAssertNil(try drafts.read(id))
        registry.clear()
    }

    func testRestartWithLostReceiptPreservesNewerInput() async throws {
        let (registry, drafts, key) = fixture()
        let old = registry.session(key)
        try await old.load { preview() }
        await old.start {
            FileWriter(base: "original", maxBytes: 4096) { [weak old] _, _ in
                old?.change("still typing")
                throw URLError(.networkConnectionLost)
            }
        }
        old.change("submitted")
        await old.save()
        let reopened = FileSession(key, drafts: drafts)
        try await reopened.load { preview("submitted") }
        XCTAssertFalse(reopened.recoverable)
        await reopened.start { writer("submitted") }
        XCTAssertNil(reopened.conflict)
        XCTAssertEqual(reopened.source, "still typing")
        XCTAssertTrue(reopened.canSave)
        await reopened.save()
        XCTAssertNil(try drafts.read(key))
    }

    func testWhitespaceDoesNotExposeDelimiters() {
        let md = MarkdownDocument("**word**")
        XCTAssertEqual(md.replacing(NSRange(location: 4, length: 0), with: " "), "**word** ")
        XCTAssertEqual(md.replacing(NSRange(location: 0, length: 0), with: " "), " **word**")
    }
}
