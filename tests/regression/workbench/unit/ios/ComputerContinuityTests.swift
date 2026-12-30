import Foundation
import Testing
@testable import PuppyOne

private final class PickerResult: ServerAgentCatalog, @unchecked Sendable {
    override func reconcile(draft: ServerDraft, preference: StarterPreference) -> ServerDraft {
        let choice = draft.choice ?? ServerAgentChoice(provider: "test-agent", model: nil, effort: nil, mode: nil)
        return ServerDraft(choice: choice, needsSelection: false)
    }
    override func rows() -> [ServerAgent] {
        [ServerAgent(id: "test-agent", label: "Test", iconKey: nil, state: .ready, models: [], modes: ["plan"])]
    }
}

private final class PickerFeed: ServerAgentFeedProtocol {
    let stream = AsyncStream<ServerAgentCatalog>.makeStream()
    func nextAgents() async throws -> ServerAgentCatalog? {
        var reader = stream.stream.makeAsyncIterator()
        return await reader.next()
    }
    func stopFollowing() { stream.continuation.finish() }
    func publish() { stream.continuation.yield(PickerResult(noHandle: .init())) }
}

@MainActor
struct ComputerContinuityTests {
    private func computer() -> Computer {
        Computer(id: "device:1", name: "Mac", shape: "macbook", color: "#000000", kind: "device", status: .online,
                 folders: ["a", "b"], folderLabels: ["a": "Notes", "b": "Notes", "view": "Shared"], registration: "r1")
    }

    @Test func filesHaveASynchronousFirstFrameAndLateReadsCannotRepopulateAfterRevocation() {
        let store = AppStore.sample()
        let nav = store.navigator
        var c = computer()
        store.directory.computers = [c]
        let files = store.workspace(c.id).files
        nav.openComputer(c.id, tab: .files)
        let cache = files.cache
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
        #expect(files.cache.rows(c.id, ["a"]) == [row])
        #expect(files.cache.file(c.id, path) == before)
        #expect(files.cache.file(c.id, ["b", "notes.md"]) == nil)
        #expect(files.cache.file("other", path) == nil)
        cache.remember(after, on: c.id, path: path)
        #expect(files.cache.file(c.id, path) == after)
        c.folderLabels["a"] = nil
        store.reconcilePlaces([c])
        cache.remember(before, on: c.id, path: path)
        #expect(files.cache.file(c.id, path) == nil)
        #expect(files.cache.rows(c.id, ["a"]) == nil)
        files.cache.remember(after, on: c.id, path: path)
        nav.switchComputer(from: c.id, to: "other")
        #expect(files.cache.file(c.id, path) == nil)
        let other = store.workspace("other").files
        other.cache.remember(after, on: "other", path: path)
        nav.reset()
        #expect(other.cache.file("other", path) == nil)
    }

    @Test func returningBeforeTheFirstReadCompletesSharesThePendingRead() async throws {
        let reads = FileReads<String>()
        let path = ["notes.md"]
        var fetches = 0
        let gate = AsyncStream<Void>.makeStream()
        let first = Task {
            try await reads.read(path) {
                fetches += 1
                for await _ in gate.stream { break }
                return "body"
            }
        }
        while fetches == 0 { await Task.yield() }
        first.cancel()
        let release = Task { @MainActor in gate.continuation.finish() }
        let result = try await reads.read(path) {
            fetches += 1
            return "duplicate"
        }
        await release.value
        _ = try await first.value
        #expect(result == "body" && fetches == 1)
    }

    @Test func leavingTheComputerInvalidatesAnUncooperativeRead() async throws {
        let store = AppStore.sample()
        store.navigator.openComputer("todo", tab: .files)
        let files = store.workspace("todo").files
        let old = files.cache
        var entered = false
        let gate = AsyncStream<Void>.makeStream()
        let pending = Task {
            try await old.folderReads.read(["docs"]) {
                entered = true
                for await _ in gate.stream { break }
                return []
            }
        }
        while !entered { await Task.yield() }
        store.navigator.switchComputer(from: "todo", to: "mac")
        gate.continuation.finish()
        await #expect(throws: CancellationError.self) { try await pending.value }
        #expect(files.cache !== old)
        #expect(files.cache.rows("todo", ["docs"]) == nil)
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
        let store = AppStore.sample()
        let nav = store.navigator
        let model = store.directory.chat("c1")!
        let chat = Route.chat(model.id)
        let file = Route.file("todo", ["root", "notes.md"])
        let folder = Route.folder("todo", ["root"])
        nav.openComputer("todo")
        nav.path.append(chat)
        model.readingOffset = CGPoint(x: 0, y: 420)
        nav.selectTab(.files, on: "todo")
        nav.path.append(contentsOf: [folder, file])
        nav.selectTab(.screen, on: "todo")
        store.toggleInput("todo")
        #expect(store.inputEnabled("todo"))
        nav.selectTab(.files, on: "todo")
        #expect(!store.inputEnabled("todo"))
        #expect(nav.path == [.computer("todo"), folder, file])
        nav.path.removeLast()
        nav.selectTab(.chats, on: "todo")
        #expect(nav.path == [.computer("todo"), chat])
        #expect(model.readingOffset?.y == 420)
        nav.path.removeLast()
        #expect(model.readingOffset == nil)
        nav.selectTab(.files, on: "todo")
        #expect(nav.path == [.computer("todo"), folder])
        nav.selectTab(.chats, on: "todo")
        #expect(nav.path == [.computer("todo")])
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
        let store = AppStore.sample()
        let nav = store.navigator
        let place = Place(cid: "device:1", folder: "a")
        nav.openComputer(place.cid)
        let picker = store.workspace(place.cid).chats.draft.picker
        var opened: [PickerFeed] = []
        func show(refresh: Bool = false, registration: String = "r1", admission: String = "first") {
            var host = computer()
            host.registration = registration
            host.target = MachineTarget(id: host.id, kind: .device, admission: "device")
            host.agentAdmissions["a"] = admission
            guard let location = AgentLocation(host, folder: place.folder) else {
                Issue.record("Expected an available folder")
                return
            }
            picker.follow(at: location, refresh: refresh) {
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
        opened[3].publish()
        let ready = ContinuousClock.now + .seconds(2)
        while picker.loading && ContinuousClock.now < ready { await Task.yield() }
        #expect(picker.choice?.provider == "test-agent")
        show(registration: "r2", admission: "regranted")
        #expect(opened.count == 5)
        #expect(picker.agents.ready.isEmpty && picker.choice == nil)
        opened[3].publish()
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
        let draft = store.workspace(c.id).chats.draft
        draft.selectFolder("a", on: c)
        draft.chat = "keep draft A"
        for root in ["a", "a", "b"] {
            let path = [root, "sub", "a plan.md"]
            nav.path.append(.file(c.id, path))
            store.editWithAI(on: c, path: path)
            #expect(nav.path == [.computer(c.id)] && nav.computerTab[c.id] == .chats)
            #expect(draft.folder == root)
            #expect(nav.filesPath[c.id] == [root, "sub"])
            #expect(draft.references == ["sub/a plan.md"])
            #expect(!nav.showNewChat && store.directory.chats(on: c.id).isEmpty)
        }
        #expect(draft.chat.isEmpty)
        draft.chat = "draft B"
        draft.selectFolder("a", on: c)
        #expect(draft.chat == "keep draft A")
        #expect(draft.references == ["sub/a plan.md"])
        #expect(c.chatFile(["view", "a.md"]) == nil)
        #expect(c.chatFile(["a", "..", "b"]) == nil)
        c.folders = ["b"]
        store.reconcilePlaces([c])
        #expect(draft.chat.isEmpty && draft.references.isEmpty)
        draft.selectFolder("b", on: c)
        #expect(draft.chat == "draft B")
        #expect(draft.references == ["sub/a plan.md"])
    }

    @Test func folderActionsStayInTheVisibleGrantAndPreserveItsDraft() {
        let store = AppStore.sample()
        let c = computer()
        store.directory.computers = [c]
        let nav = store.navigator
        let draft = store.workspace(c.id).chats.draft
        nav.openComputer(c.id, tab: .files)
        draft.selectFolder("a", on: c)
        draft.chat = "Keep this"
        let path = ["a", "notes"]
        nav.showFolder(path, on: c.id)
        store.editWithAI(on: c, path: ["b"], folder: true)
        #expect(nav.computerTab[c.id] == .files)
        store.editWithAI(on: c, path: path, folder: true)
        #expect(nav.computerTab[c.id] == .chats)
        #expect(draft.folder == "a" && nav.filesPath[c.id] == path)
        #expect(draft.references == ["notes"] && draft.folderReferences == ["notes"])
        nav.path.append(.folder(c.id, path))
        store.editWithAI(on: c, path: path, folder: true)
        #expect(draft.references == ["notes"] && draft.chat == "Keep this")
        nav.selectTab(.files, on: c.id)
        #expect(nav.path.last == .folder(c.id, path))
        nav.path.removeLast()
        nav.showFolder(["b"], on: c.id)
        store.editWithAI(on: c, path: ["b"], folder: true)
        #expect(draft.folder == "b" && draft.references.isEmpty && draft.folderReferences.isEmpty)
        #expect(c.chatFile(["view"], folder: true) == nil)
        #expect(c.chatFile(["a"]) == nil)
        #expect(!nav.showNewChat && store.directory.chats(on: c.id).isEmpty)
        draft.selectFolder("a", on: c)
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
        #expect(store.workspace(c.id).chats.draft.references.isEmpty)
    }
}

extension ComputerContinuityTests {
    @Test func directoryDenialOnlyClearsTheAffectedGrant() {
        let store = AppStore.sample()
        let host = computer()
        store.directory.computers = [host]
        func row(_ id: String, _ folder: String, _ session: String?) -> ChatModel {
            ChatModel(id: id, c: host.id, f: folder, a: "codex", t: "Title", tm: "", st: .done, sessionId: session)
        }
        let denied = row("one", "a", "shared-id")
        denied.serverProject = ("private", "Private", 0, 0)
        store.directory.setChats([denied, row("draft", "a", nil), row("other", "b", "shared-id")])
        store.forgetDirectoryChats(on: host.id, folder: "a")
        #expect(Set(store.directory.chats(on: host.id).map(\.id)) == ["draft", "other"])
    }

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
        rows[0].serverProject = ("p", "Notes", 1, 1)
        rows[1].serverProject = ("q", "Notes", 0, 0)
        rows[2].serverProject = ("p", "Notes", 1, 0)
        let grouped = directory.groups(on: host, history: false)
        #expect(grouped.map(\.id) == ["a:q", "a:p", "a"])
        #expect(grouped[1].chats.map(\.id) == ["a-2", "a-0"])
        #expect(grouped.flatMap(\.chats).allSatisfy { $0.f == "a" })
    }
}
