import SwiftUI
import UIKit
import XCTest
@testable import PuppyOne

/// Exercise the real file route and its sibling dock. Only the workspace is a fixture.
@MainActor
final class FileInlineTests: XCTestCase {
    private final class Layout {
        var dockHeight: CGFloat?
    }

    /// A paired device may launch the runner behind the lock screen. Do not
    /// start the view checks until UIKit can actually present a window.
    static func activeScene() async throws -> UIWindowScene {
        func foreground() -> UIWindowScene? {
            UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
                .first { $0.activationState == .foregroundActive }
        }
        for _ in 0..<200 {
            if let scene = foreground() { return scene }
            try await Task.sleep(for: .milliseconds(100))
        }
        return try XCTUnwrap(foreground(), "Unlock the phone and keep the test app in the foreground.")
    }

    private func waitFor(_ condition: () -> Bool) async throws {
        for _ in 0..<100 {
            if condition() { return }
            try await Task.sleep(for: .milliseconds(30))
        }
        XCTAssertTrue(condition())
    }

    private func editor(in view: UIView) -> FileTextView? {
        if let text = view as? FileTextView { return text }
        for child in view.subviews {
            if let text = editor(in: child) { return text }
        }
        return nil
    }

    func testFileOpensInlineAndDockReturnsAfterTyping() async throws {
        try await exerciseFile(writable: true)
    }

    func testReadOnlyFileNeverAcquiresWriter() async throws {
        try await exerciseFile(writable: false)
    }

    private func exerciseFile(writable: Bool) async throws {
        let backend = InlineWorkspace(writable: writable)
        let store = AppStore(backend: backend, preferences: Preferences.ephemeral())
        let cid = try XCTUnwrap(store.directory.computers.first(where: { $0.isCloud })?.id)
        let path = ["周报.md"]
        store.filesState[cid] = .ready
        store.navigator.path = [.file(cid, path)]
        let scene = try await Self.activeScene()
        let previous = scene.keyWindow
        let window = UIWindow(windowScene: scene)
        defer {
            window.isHidden = true
            previous?.makeKey()
        }
        let layout = Layout()
        let root = VStack(spacing: 0) {
            NavigationStack { CoreFileView(cid: cid, path: path) }
            ComputerDock().onGeometryChange(for: CGFloat.self) { $0.size.height } action: { layout.dockHeight = $0 }
        }.environment(store)
        let host = UIHostingController(rootView: root)
        window.rootViewController = host
        window.makeKeyAndVisible()
        try await waitFor { self.editor(in: host.view) != nil && (layout.dockHeight ?? 0) > 0 }
        let text = try XCTUnwrap(editor(in: host.view))
        XCTAssertFalse(text.isFirstResponder)
        XCTAssertTrue(text.text.contains("今天完成"))
        XCTAssertFalse(text.text.contains("**"))
        XCTAssertEqual(text.isEditable, writable)
        XCTAssertEqual(backend.opens, writable ? 1 : 0)
        XCTAssertEqual(backend.writes, 0)
        guard writable else { return }
        let session = try await store.previewSession(cid, path: path)
        defer { session.discard() }
        XCTAssertTrue(text.becomeFirstResponder())
        try await waitFor { layout.dockHeight == 0 }
        text.selectedRange = (text.text as NSString).range(of: "今天")
        text.insertText("明天")
        XCTAssertTrue(session.canSave)
        XCTAssertEqual(backend.writes, 0)
        try await waitFor { backend.writes == 1 && !session.hasPendingChanges }
        XCTAssertEqual(backend.writes, 1)
        XCTAssertTrue(backend.text.contains("**明天完成**"))
        XCTAssertTrue(text.isEditable)
        XCTAssertFalse(session.hasPendingChanges)
        text.selectedRange = (text.text as NSString).range(of: "明天")
        text.insertText("周五")
        XCTAssertTrue(text.resignFirstResponder())
        try await waitFor { (layout.dockHeight ?? 0) > 0 && backend.writes == 2 }
        XCTAssertTrue(backend.text.contains("**周五完成**"))
    }
}

@MainActor
private final class InlineWorkspace: Backend, FileBrowser {
    let sample = SampleBackend()
    let writable: Bool
    var text = "# 项目进展\n\n**今天完成**\n\n- [ ] 核对报告\n"
    var opens = 0
    var writes = 0
    let fileAccount: String? = UUID().uuidString

    init(writable: Bool) { self.writable = writable }
    var initialState: BackendInitialState { sample.initialState }
    var account: any AccountService { sample }
    var directory: any ComputerDirectory { sample }
    var chats: any ChatService { sample }
    var files: (any FileBrowser)? { self }
    var screen: (any ScreenService)? { nil }
    var agents: (any PersonalAgents)? { nil }
    var admin: (any ComputerAdmin)? { nil }
    var provisioning: (any ComputerProvisioning)? { nil }
    var chatEditing: (any ChatEditing)? { nil }
    var terminal: (any TerminalService)? { nil }
    var localContent: (any LocalContent)? { nil }
    func attach(sink: any BackendSink) { sample.attach(sink: sink) }
    func start() {}
    func fileGrants() -> (read: Set<String>, write: Set<String>) { ([], []) }
    func openFiles(computerId: String, again: Bool) -> FilesState { .ready }
    func listFiles(computerId: String, path: String) async throws -> [FileEntry] { [] }
    func readFile(computerId: String, path: String) async throws -> FileContent { throw AppStore.ServiceUnavailable() }
    func versions(computerId: String, more: Bool) async throws -> VersionList { throw AppStore.ServiceUnavailable() }
    func version(computerId: String, versionId: String) async throws -> VersionInfo { throw AppStore.ServiceUnavailable() }

    func preview(computerId: String, path: [String]) async throws -> MobileFilePreview {
        MobileFilePreview(content: .text(text: text, kind: "markdown", language: nil), editor: .markdown,
                          readOnlyReason: writable ? nil : "Read only")
    }

    func edit(computerId: String, path: [String]) async throws -> FileWriter {
        opens += 1
        guard writable else { throw AppStore.ServiceUnavailable() }
        return FileWriter(base: text) { base, next in
            guard self.text == base else { return .conflict(current: self.text) }
            self.writes += 1
            self.text = next
            return .saved(text: next)
        }
    }
}
