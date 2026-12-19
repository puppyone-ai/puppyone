import Foundation
import Testing
@testable import PuppyOne

private final class PickerResult: HostAgentCatalog, @unchecked Sendable {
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
