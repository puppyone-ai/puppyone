import Foundation
import Testing
@testable import PuppyOne

private final class PickerResult: HostAgentCatalog, @unchecked Sendable {
    override func draftDefault() -> HostAgentChoice? {
        HostAgentChoice(provider: "test-agent", model: nil, effort: nil, mode: nil)
    }
    override func rows() -> [HostAgent] {
        [HostAgent(id: "test-agent", label: "Test", iconKey: nil, state: .ready, models: [], modes: ["plan"])]
    }
    override func selection(previous: HostAgentChoice?, allowDefault: Bool) -> HostAgentChoice? { previous }
}

private final class PickerFeed: HostAgentFeedProtocol {
    let stream = AsyncStream<HostAgentCatalog>.makeStream()
    func nextAgents() async throws -> HostAgentCatalog? {
        var reader = stream.stream.makeAsyncIterator()
        return await reader.next()
    }
    func stopFollowing() { stream.continuation.finish() }
    func publish() { stream.continuation.yield(PickerResult(noHandle: .init())) }
}

@MainActor
struct ComputerContinuityTests {
    private func computer() -> Computer {
        Computer(id: "device:1", name: "Mac", shape: "macbook", color: "#000000", kind: "local", status: .online,
                 folders: ["a", "b"], folderLabels: ["a": "Notes", "b": "Notes", "view": "Shared"], registration: "r1")
    }

    @Test func filesHaveASynchronousFirstFrameAndLateReadsCannotRepopulateAfterRevocation() {
        let nav = Navigator()
        let c = computer()
        nav.openComputer(c.id, tab: .files)
        let cache = nav.fileCache
        let path = ["a", "notes.md"]
        let before = FileContent.text(text: "one", kind: "markdown", language: nil)
        let after = FileContent.text(text: "two", kind: "markdown", language: nil)
        let row = FileItem(name: "notes.md", kind: "markdown", folder: false, when: "now")
        #expect(cache.rows(c.id, ["a"]) == nil)
        cache.remember([row], on: c.id, path: ["a"])
        nav.path.append(.file(c.id, path))
        cache.remember(before, on: c.id, path: path)
        nav.selectTab(.screen, on: c.id)
        nav.selectTab(.chats, on: c.id)
        nav.selectTab(.files, on: c.id)
        #expect(nav.fileCache.rows(c.id, ["a"]) == [row])
        #expect(nav.fileCache.file(c.id, path) == before)
        #expect(nav.fileCache.file(c.id, ["b", "notes.md"]) == nil)
        #expect(nav.fileCache.file("other", path) == nil)
        cache.remember(after, on: c.id, path: path)
        #expect(nav.fileCache.file(c.id, path) == after)
        nav.revokeFolders(on: c, paths: ["a"], agents: [])
        cache.remember(before, on: c.id, path: path)
        #expect(nav.fileCache.file(c.id, path) == nil)
        #expect(nav.fileCache.rows(c.id, ["a"]) == nil)
        nav.fileCache.remember(after, on: c.id, path: path)
        nav.switchComputer(from: c.id, to: "other")
        #expect(nav.fileCache.file(c.id, path) == nil)
        nav.fileCache.remember(after, on: "other", path: path)
        nav.reset()
        #expect(nav.fileCache.file("other", path) == nil)
    }

    @Test func filesKeepOnlyBoundedRecentSnapshots() {
        let cache = FileTabCache()
        let row = FileItem(name: "test", kind: "text", folder: false, when: "now")
        for i in 0..<4 { cache.remember([row], on: "c", path: ["\(i)"]) }
        #expect(cache.rows("c", ["0"]) == nil)
        #expect(cache.rows("c", ["1"]) == [row])
        cache.remember(Array(repeating: row, count: 2_001), on: "c", path: ["1"])
        #expect(cache.rows("c", ["1"]) == nil)
        cache.remember([], on: "c", path: ["1"])
        #expect(cache.rows("c", ["1"]) == [])
        let file = FileContent.text(text: "a", kind: "markdown", language: nil)
        cache.remember(file, on: "c", path: ["a"])
        cache.remember(file, on: "c", path: ["b"])
        #expect(cache.file("c", ["a"]) == nil)
        cache.remember(.bytes(bytes: Data(count: 4_194_305), mime: "application/pdf", kind: "pdf"), on: "c", path: ["b"])
        #expect(cache.file("c", ["b"]) == nil)
    }

    @Test func eachTabOwnsItsBackStackAndAnExplicitPopSticks() {
        let nav = Navigator()
        let chat = Route.chat("one")
        let file = Route.file("a", ["root", "notes.md"])
        let folder = Route.folder("a", ["root"])
        nav.openComputer("a")
        nav.path.append(chat)
        nav.readingOffsets[chat] = CGPoint(x: 0, y: 420)
        nav.selectTab(.files, on: "a")
        nav.path.append(contentsOf: [folder, file])
        nav.selectTab(.screen, on: "a")
        nav.tookOver.insert("a")
        nav.selectTab(.files, on: "a")
        #expect(nav.tookOver.isEmpty)
        #expect(nav.path == [.computer("a"), folder, file])
        nav.path.removeLast()
        nav.selectTab(.chats, on: "a")
        #expect(nav.path == [.computer("a"), chat])
        #expect(nav.readingOffsets[chat]?.y == 420)
        nav.path.removeLast()
        #expect(nav.readingOffsets[chat] == nil)
        nav.selectTab(.files, on: "a")
        #expect(nav.path == [.computer("a"), folder])
        nav.selectTab(.chats, on: "a")
        #expect(nav.path == [.computer("a")])
    }

    @Test func directLinksAndChangesOpenedFromChatHaveIndependentDestinations() {
        let nav = Navigator()
        let diff = Route.diff("a", "revision", "README.md")
        nav.path = [.chat("one"), diff]
        nav.selectTab(.screen, on: "a")
        #expect(nav.path == [.computer("a")])
        nav.selectTab(.files, on: "a")
        #expect(nav.path == [.computer("a"), diff])
        nav.selectTab(.chats, on: "a")
        #expect(nav.path == [.computer("a"), .chat("one")])
        nav.selectTab(.files, on: "a")
        nav.selectTab(.chats, on: "a") { _ in false }
        #expect(nav.path == [.computer("a")])
    }

    @Test func hiddenDetailsRespectDeletionRevocationAndComputerLifetime() {
        let nav = Navigator()
        let c = computer()
        let id = c.id
        func parkBoth() {
            nav.openComputer(id)
            nav.path.append(.chat("one"))
            nav.selectTab(.files, on: id)
            nav.showFolder(["a"], on: id)
            nav.path.append(.file(id, ["a", "plan.md"]))
            nav.selectTab(.screen, on: id)
        }
        func expectRoots() {
            for tab in [ComputerTab.chats, .files] {
                nav.selectTab(tab, on: id)
                #expect(nav.path == [.computer(id)])
            }
        }
        parkBoth()
        nav.removeChatRoutes("one")
        nav.revokeFolders(on: c, paths: ["a"], agents: ["a"])
        #expect(nav.filesPath[id] == [])
        expectRoots()
        parkBoth()
        nav.switchComputer(from: id, to: "other")
        nav.selectTab(.chats, on: "other")
        #expect(nav.path == [.computer("other")])
        nav.switchComputer(from: "other", to: id)
        expectRoots()
        parkBoth()
        nav.reset()
        nav.openComputer(id)
        expectRoots()
    }

    @Test func tabsAndPushedDetailsShareEvenAnInFlightReadWhileRefreshIsOneShot() async throws {
        let nav = Navigator()
        let place = Place(cid: "device:1", folder: "a")
        nav.openComputer(place.cid)
        let picker = nav.draft(for: place.cid).picker
        var opened: [PickerFeed] = []
        func show(refresh: Bool = false, registration: String = "r1") {
            picker.follow(at: place, registration: registration, refresh: refresh) {
                let feed = PickerFeed()
                opened.append(feed)
                return feed
            }
        }
        show()
        nav.selectTab(.files, on: place.cid)
        nav.path.append(.file(place.cid, ["a", "Note.md"]))
        nav.selectTab(.chats, on: place.cid)
        show()
        #expect(opened.count == 1)
        opened[0].publish()
        let deadline = ContinuousClock.now + .seconds(2)
        while picker.loading && ContinuousClock.now < deadline { await Task.yield() }
        #expect(picker.picked?.id == "test-agent")
        picker.choose(try #require(picker.agents.ready.first))
        picker.setMode("plan")
        nav.selectTab(.screen, on: place.cid)
        nav.selectTab(.chats, on: place.cid)
        show()
        #expect(opened.count == 1)
        #expect(picker.choice?.mode == "plan")
        show(refresh: true)
        show()
        #expect(opened.count == 2)
        #expect(picker.picked?.id == "test-agent")
        nav.path.removeAll()
        nav.openComputer(place.cid)
        show()
        #expect(opened.count == 3)
        #expect(picker.choice?.mode == "plan")
        show(registration: "r2")
        #expect(opened.count == 4)
        #expect(picker.agents.ready.isEmpty && picker.choice == nil)
        opened[2].publish()
        await Task.yield()
        #expect(picker.agents.ready.isEmpty)
        nav.reset()
    }

    @Test func fileReferencesNeverCrossGrantsEvenWhenLabelsMatch() {
        let store = AppStore.sample()
        var c = computer()
        store.directory.computers = [c]
        let nav = store.navigator
        nav.openComputer(c.id, tab: .files)
        let draft = nav.draft(for: c.id)
        nav.selectChatFolder("a", on: c)
        draft.chat = "keep draft A"
        for root in ["a", "a", "b"] {
            let path = [root, "sub", "a plan.md"]
            nav.path.append(.file(c.id, path))
            store.editWithAI(on: c, path: path)
            #expect(nav.path == [.computer(c.id)] && nav.computerTab[c.id] == .chats)
            #expect(nav.chatFolder[c.id] == root)
            #expect(nav.filesPath[c.id] == [root, "sub"])
            #expect(draft.references == ["sub/a plan.md"])
            #expect(!nav.showNewChat && store.directory.chats(on: c.id).isEmpty)
        }
        #expect(draft.chat.isEmpty)
        draft.chat = "draft B"
        nav.selectChatFolder("a", on: c)
        #expect(draft.chat == "keep draft A")
        #expect(draft.references == ["sub/a plan.md"])
        #expect(c.chatFile(["view", "a.md"]) == nil)
        #expect(c.chatFile(["a", "..", "b"]) == nil)
        c.folders = ["b"]
        store.reconcilePlaces([c])
        #expect(draft.chat.isEmpty && draft.references.isEmpty)
        nav.selectChatFolder("b", on: c)
        #expect(draft.chat == "draft B")
        #expect(draft.references == ["sub/a plan.md"])
    }

    @Test func folderActionsStayInTheVisibleGrantAndPreserveItsDraft() {
        let store = AppStore.sample()
        let c = computer()
        store.directory.computers = [c]
        let nav = store.navigator
        let draft = nav.draft(for: c.id)
        nav.openComputer(c.id, tab: .files)
        nav.selectChatFolder("a", on: c)
        draft.chat = "Keep this"
        let path = ["a", "notes"]
        nav.showFolder(path, on: c.id)
        store.editWithAI(on: c, path: ["b"], folder: true)
        #expect(nav.computerTab[c.id] == .files)
        store.editWithAI(on: c, path: path, folder: true)
        #expect(nav.computerTab[c.id] == .chats)
        #expect(nav.chatFolder[c.id] == "a" && nav.filesPath[c.id] == path)
        #expect(draft.references == ["notes"] && draft.folderReferences == ["notes"])
        nav.path.append(.folder(c.id, path))
        store.editWithAI(on: c, path: path, folder: true)
        #expect(draft.references == ["notes"] && draft.chat == "Keep this")
        nav.selectTab(.files, on: c.id)
        #expect(nav.path.last == .folder(c.id, path))
        nav.path.removeLast()
        nav.showFolder(["b"], on: c.id)
        store.editWithAI(on: c, path: ["b"], folder: true)
        #expect(nav.chatFolder[c.id] == "b" && draft.references.isEmpty && draft.folderReferences.isEmpty)
        #expect(c.chatFile(["view"], folder: true) == nil)
        #expect(c.chatFile(["a"]) == nil)
        #expect(!nav.showNewChat && store.directory.chats(on: c.id).isEmpty)
        nav.selectChatFolder("a", on: c)
        #expect(draft.chat == "Keep this" && draft.folderReferences == ["notes"])
        draft.references = []
        #expect(draft.folderReferences.isEmpty)
    }

    @Test func changedRegistrationAndLateFileActionsCannotRedirectNavigation() {
        let store = AppStore.sample()
        let c = computer()
        let path = ["a", "notes.md"]
        store.directory.computers = [c]
        let nav = store.navigator
        nav.path = [.computer(c.id), .file(c.id, path)]
        store.directory.computers[0].registration = "r2"
        store.editWithAI(on: c, path: path)
        #expect(nav.path.last == .file(c.id, path))
        nav.selectTab(.screen, on: c.id)
        store.editWithAI(on: store.directory.computers[0], path: path)
        #expect(nav.computerTab[c.id] == .screen)
        #expect(nav.draft(for: c.id).references.isEmpty)
    }
}

extension ComputerContinuityTests {
    @Test func chatGroupsUseGrantedIdsAndExcludeDraftsAndHistoryFromCounts() {
        var host = computer()
        func row(_ i: Int, _ folder: String, hidden: Bool = false) -> ChatModel {
            let chat = ChatModel(id: "\(folder)-\(i)", c: host.id, f: folder, a: "codex", t: "Chat",
                                 tm: "", st: .done, sessionId: "session-\(i)")
            chat.historyOnly = hidden
            return chat
        }
        var rows = (0..<25).map { row($0, "a", hidden: $0 >= 20) }
        rows += (0..<3).map { row($0, "b", hidden: $0 >= 2) }
        rows.append(row(1, "view"))
        rows.append(ChatModel(id: "draft", c: host.id, f: "a", a: "codex", t: "", tm: "", st: .draft))
        let directory = ChatDirectory(computers: [host], chats: rows, folded: [])
        #expect(directory.groups(on: host, history: false).map(\.chats.count) == [20, 2])
        #expect(directory.groups(on: host, history: true).map(\.chats.count) == [25, 3])
        host.folders = ["a"]
        #expect(directory.groups(on: host, history: false).map(\.chats.count) == [20])
        #expect(directory.groups(on: host, history: true).map(\.chats.count) == [25])
        rows[0].hostProject = ("p", "Notes", 1, 1)
        rows[1].hostProject = ("q", "Notes", 0, 0)
        rows[2].hostProject = ("p", "Notes", 1, 0)
        let grouped = directory.groups(on: host, history: false)
        #expect(grouped.map(\.id) == ["a:q", "a:p", "a"])
        #expect(grouped[1].chats.map(\.id) == ["a-2", "a-0"])
        #expect(grouped.flatMap(\.chats).allSatisfy { $0.f == "a" })
    }
}
