import SwiftUI
import Synchronization
import UIKit
import XCTest
@testable import PuppyOne

/// Exercise the real file route and its sibling dock. Only the workspace is a fixture.
@MainActor
final class FileInlineTests: XCTestCase {
    @Observable fileprivate final class Layout {
        var dockHeight: CGFloat?
        var phase = ScenePhase.active
    }

    private struct TestScene<Content: View>: View {
        let layout: Layout
        let content: Content

        var body: some View {
            content.environment(\.scenePhase, layout.phase)
        }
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

    func testSwitchingDuringFirstPreviewSharesReadAndResumesEditor() async throws {
        let backend = InlineWorkspace(writable: true)
        let store = AppStore(backend: backend, preferences: Preferences.ephemeral())
        let cid = try XCTUnwrap(store.directory.computers.first(where: { $0.isCloud })?.id)
        let path = ["notes.md"]
        store.workspace(cid).files.state = .ready
        store.navigator.path = [.computer(cid), .file(cid, path)]
        let gate = AsyncStream<Void>.makeStream()
        backend.gate = gate.stream
        let first = Task { try await store.previewSession(cid, path: path) }
        try await waitFor { backend.previewCount == 1 }
        store.navigator.selectTab(.chats, on: cid)
        first.cancel()
        store.navigator.selectTab(.files, on: cid)
        let release = Task { @MainActor in gate.continuation.finish() }
        let returned = try await store.previewSession(cid, path: path)
        await release.value
        _ = try? await first.value
        XCTAssertEqual(backend.previewCount, 1)
        XCTAssertNotNil(returned.content)
        XCTAssertTrue(returned.needsWriter)
        XCTAssertTrue(store.cachedPreview(cid, path: path) === returned)
    }

    func testRepeatedProjectIDDoesNotAdoptThePreviousEditorOrItsPendingPreview() async throws {
        let backend = InlineWorkspace(writable: true)
        let store = AppStore(backend: backend, preferences: Preferences.ephemeral())
        var computer = try XCTUnwrap(store.directory.computers.first(where: { $0.isCloud }))
        let path = ["notes.md"]
        let cid = computer.id
        store.workspace(cid).files.state = .ready
        let old = try await store.previewSession(cid, path: path)
        await old.start { try await store.fileWriter(cid, path: path, for: old) }
        old.change("draft")
        let gate = AsyncStream<Void>.makeStream()
        backend.gate = gate.stream
        let pending = Task { try await store.previewSession(cid, path: ["other.md"]) }
        try await waitFor { backend.previewCount == 2 }
        computer.target = MachineTarget(id: cid, kind: .cloud, admission: "replacement")
        store.backendDidUpdateComputers([computer], spaces: [], loadState: .ready)
        gate.continuation.finish()
        let stale = try? await pending.value
        XCTAssertNil(stale)
        XCTAssertTrue(old.revoked)
        await old.save()
        XCTAssertEqual(backend.writes, 0)
        XCTAssertNil(store.cachedPreview(cid, path: path))
        XCTAssertNil(store.cachedPreview(cid, path: ["other.md"]))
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
        store.workspace(cid).files.state = .ready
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
        // A UIHostingController created outside WindowGroup has no scene phase.
        let host = UIHostingController(rootView: TestScene(layout: layout, content: root))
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
        try await waitFor { backend.watch != nil }
        if writable {
            XCTAssertTrue(text.becomeFirstResponder())
            try await waitFor { layout.dockHeight == 0 }
        }
        backend.text = "# 来自电脑\n\n**今天完成**\n"
        backend.watch?.signal()
        try await waitFor { text.text.contains("来自电脑") }
        XCTAssertTrue(self.editor(in: host.view) === text)
        XCTAssertEqual(text.isFirstResponder, writable)
        XCTAssertEqual(text.isEditable, writable)
        XCTAssertEqual(backend.opens, writable ? 2 : 0)
        XCTAssertEqual(backend.writes, 0)
        guard writable else {
            let previous = try XCTUnwrap(backend.watch)
            layout.phase = .background
            try await waitFor { previous.stopped }
            backend.text = "# 新版本\n"
            layout.phase = .active
            try await waitFor { text.text.contains("新版本") }
            XCTAssertFalse(text.isEditable)
            XCTAssertEqual(backend.opens, 0)
            return
        }
        let session = try await store.previewSession(cid, path: path)
        defer { session.discard() }
        text.selectedRange = (text.text as NSString).range(of: "今天")
        text.insertText("明天")
        XCTAssertTrue(session.canSave)
        XCTAssertEqual(backend.writes, 0)
        try await waitFor { backend.writes == 1 && !session.hasPendingChanges }
        XCTAssertEqual(backend.writes, 1)
        XCTAssertTrue(backend.text.contains("**明天完成**"))
        XCTAssertTrue(backend.text.contains("来自电脑"))
        let serial = session.serial
        backend.watch?.signal()
        try await waitFor { backend.opens >= 3 }
        XCTAssertEqual(session.serial, serial)
        XCTAssertTrue(session.canUndo)
        XCTAssertTrue(text.isEditable)
        XCTAssertFalse(session.hasPendingChanges)
        text.selectedRange = (text.text as NSString).range(of: "明天")
        text.insertText("周五")
        XCTAssertTrue(text.resignFirstResponder())
        try await waitFor { (layout.dockHeight ?? 0) > 0 && backend.writes == 2 }
        XCTAssertTrue(backend.text.contains("**周五完成**"))
    }
}

private final class InlineWatch: FileWatch {
    private let events = AsyncStream<Void>.makeStream(bufferingPolicy: .bufferingNewest(1))
    private let finished = Mutex(false)
    var stopped: Bool { finished.withLock { $0 } }
    func signal() { events.continuation.yield(()) }
    func stop() {
        finished.withLock { $0 = true }
        events.continuation.finish()
    }
    func nextChange(visibleBytes: UInt64) async throws -> Bool {
        for await _ in events.stream { return true }
        return false
    }
}

@MainActor
private final class InlineWorkspace: Backend, FileBrowser {
    let sample = SampleBackend()
    let writable: Bool
    var text = "# 项目进展\n\n**今天完成**\n\n- [ ] 核对报告\n"
    var previewCount = 0
    var gate: AsyncStream<Void>?
    var opens = 0
    var writes = 0
    var watch: InlineWatch?
    let fileAccount: String? = UUID().uuidString

    init(writable: Bool) { self.writable = writable }
    var initialState: BackendInitialState {
        var state = sample.initialState
        for index in state.computers.indices where state.computers[index].isCloud {
            let id = state.computers[index].id
            state.computers[index].target = MachineTarget(id: id, kind: .cloud, admission: "inline")
        }
        return state
    }
    var account: any AccountService { sample }
    var directory: any ComputerDirectory { sample }
    var chats: any ChatService { sample }
    var files: (any FileBrowser)? { self }
    var screen: (any ScreenService)? { nil }
    var agents: (any CloudAgentService)? { nil }
    var admin: (any ComputerAdmin)? { nil }
    var provisioning: (any ComputerProvisioning)? { nil }
    var chatEditing: (any ChatEditing)? { nil }
    var terminal: (any TerminalService)? { nil }
    var localContent: (any LocalContent)? { nil }
    func attach(sink: any BackendSink) { sample.attach(sink: sink) }
    func start() {}
    func openFiles(target: MachineTarget, again: Bool) -> FilesState { .ready }
    func listFiles(_ file: FileLocation) async throws -> [FileEntry] { [] }
    func readFile(_ file: FileLocation) async throws -> FileContent { throw AppStore.ServiceUnavailable() }
    func versions(target: MachineTarget, more: Bool) async throws -> VersionList { throw AppStore.ServiceUnavailable() }
    func version(target: MachineTarget, versionId: String) async throws -> VersionInfo { throw AppStore.ServiceUnavailable() }

    func preview(_ file: FileLocation) async throws -> MobileFilePreview {
        previewCount += 1
        if let gate { for await _ in gate { break } }
        return MobileFilePreview(content: .text(text: text, kind: "markdown", language: nil), editor: .markdown, maxBytes: 4096,
                          readOnlyReason: writable ? nil : "Read only")
    }

    func watchFile(_ file: FileLocation) async throws -> any FileWatch {
        let current = InlineWatch()
        if watch != nil { current.signal() }
        watch = current
        return current
    }

    func edit(_ file: FileLocation) async throws -> FileWriter {
        opens += 1
        guard writable else { throw AppStore.ServiceUnavailable() }
        return FileWriter(base: text, maxBytes: 4096) { base, next in
            guard self.text == base else { return .conflict(current: self.text) }
            self.writes += 1
            self.text = next
            return .saved(text: next)
        }
    }
}
