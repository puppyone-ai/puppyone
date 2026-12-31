import UIKit
import XCTest
@testable import PuppyOne

@MainActor
final class FileTextKitTests: XCTestCase {
    func testCompositionDoesNotSavePhoneticsAndPreservesMarkup() async throws {
        let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let key = FileIdentity(account: "sample", computer: "demo", registration: nil, path: ["a.md"])
        let s = FileSession(key, drafts: DraftStore(root: root))
        let original = "# 周报\n\n- [ ] **任务** 🐕\n"
        try await s.load {
            MobileFilePreview(content: .text(text: original, kind: "markdown", language: nil), editor: .markdown, maxBytes: 4096, readOnlyReason: nil)
        }
        await s.start { FileWriter(base: original, maxBytes: 4096) { _, text in .saved(text: text) } }
        let coordinator = FileTextSurface.Coordinator(s)
        let view = FileTextView(frame: CGRect(x: 0, y: 0, width: 370, height: 600))
        view.delegate = coordinator
        coordinator.draw(view)
        XCTAssertEqual(view.text, "周报\n\n☐ 任务 🐕\n")
        view.selectedRange = NSRange(location: 2, length: 0)
        view.setMarkedText("zhong", selectedRange: NSRange(location: 5, length: 0))
        coordinator.textViewDidChange(view)
        XCTAssertTrue(s.composing)
        XCTAssertFalse(s.canSave)
        XCTAssertEqual(s.source, original)
        view.setMarkedText("中", selectedRange: NSRange(location: 1, length: 0))
        view.unmarkText()
        coordinator.textViewDidChange(view)
        XCTAssertFalse(s.composing)
        XCTAssertEqual(s.source, "# 周报中\n\n- [ ] **任务** 🐕\n")
        XCTAssertTrue(s.canSave)
        s.flush()
        XCTAssertEqual(try s.drafts.read(key)?.source, s.source)
        s.undo()
        XCTAssertEqual(s.source, original)
        s.discard()
    }

    func testRenderedStylesAndLockedTable() throws {
        let md = MarkdownDocument("# Title\n\n**Bold** and *italic*\n\n| A | B |\n|---|---|\n| 1 | 2 |\n")
        let rendered = md.attributed(editing: true)
        let title = try XCTUnwrap(rendered.attribute(.font, at: 0, effectiveRange: nil) as? UIFont)
        XCTAssertTrue(title.fontDescriptor.symbolicTraits.contains(.traitBold))
        XCTAssertFalse(rendered.string.contains("**"))
        let table = (rendered.string as NSString).range(of: "1\t2")
        XCTAssertNotEqual(table.location, NSNotFound)
        XCTAssertNil(md.replacing(table, with: "3"))
    }

    func testCompactGridFitsThreeColumnsAndKeepsWiderFilesScrollable() {
        let width = DelimitedTableSurface.columnWidth(count: 3, available: 402)
        XCTAssertEqual(width * 3, 402, accuracy: 0.1)
        XCTAssertGreaterThan(DelimitedTableSurface.columnWidth(count: 6, available: 402) * 6, 402)
    }

    func testMultilineCellComposition() async throws {
        let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let id = FileIdentity(account: "demo", computer: "project", registration: nil, path: ["a.csv"])
        let s = FileSession(id, drafts: DraftStore(root: root))
        let initial = "001,hello"
        try await s.load {
            MobileFilePreview(content: .text(text: initial, kind: "spreadsheet", language: nil), editor: .csv, maxBytes: 4096, readOnlyReason: nil)
        }
        await s.start { FileWriter(base: initial, maxBytes: 4096) { _, text in .saved(text: text) } }
        let editor = CellEditor.Coordinator(s, IndexPath(item: 1, section: 0))
        let view = FileTextView()
        view.text = "hello"
        view.selectedRange = NSRange(location: 5, length: 0)
        view.setMarkedText("ni", selectedRange: NSRange(location: 2, length: 0))
        editor.textViewDidChange(view)
        XCTAssertEqual(s.source, initial)
        view.setMarkedText("你", selectedRange: NSRange(location: 1, length: 0))
        view.unmarkText()
        editor.textViewDidChange(view)
        XCTAssertEqual(s.source, "001,hello你")
        view.text = "hello你,\n中文"
        editor.textViewDidChange(view)
        XCTAssertEqual(s.source, "001,\"hello你,\n中文\"")
        s.discard()
    }
}
