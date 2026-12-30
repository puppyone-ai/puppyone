import UIKit
import XCTest
@testable import PuppyOne

private final class ModelCatalog: ServerAgentCatalog, @unchecked Sendable {
    override func rows() -> [ServerAgent] {
        let models = [
            AgentModelInfo(id: "a", label: "Model A", efforts: [], defaultEffort: nil, isDefault: false),
            AgentModelInfo(id: "b", label: "Model B", efforts: ["low", "high"], defaultEffort: "low", isDefault: true)
        ]
        return [("pi", "Pi"), ("codex", "Codex"), ("antigravity", "Antigravity"), ("puppyone-agent", "Built-in Agent")]
            .map { ServerAgent(id: $0.0, label: $0.1, iconKey: nil, state: .ready, models: models, modes: []) }
    }
    override func reconcile(draft: ServerDraft, preference: StarterPreference) -> ServerDraft {
        if draft.choice?.model == "a" { return ServerDraft(choice: nil, needsSelection: true) }
        let choice = draft.choice ?? ServerAgentChoice(provider: "pi", model: "b", effort: "low", mode: nil)
        return ServerDraft(choice: choice, needsSelection: false)
    }
}

private final class ModelFeed: ServerAgentFeedProtocol {
    let stream = AsyncStream<ServerAgentCatalog>.makeStream()
    func nextAgents() async throws -> ServerAgentCatalog? {
        var reader = stream.stream.makeAsyncIterator()
        return await reader.next()
    }
    func stopFollowing() { stream.continuation.finish() }
    func publish() { stream.continuation.yield(ModelCatalog(noHandle: .init())) }
}

@MainActor
private final class ModelHandle: ChatHandle, ChatSelection {
    var accepted = true
    var provider: String?
    var model: String?
    func choose(cliId: String?, model: String?, effort: String?) -> Bool {
        provider = cliId
        self.model = model
        return accepted
    }
    func refreshHistory() -> Bool { false }
    func snapshot() async -> ChatSnapshot { fatalError("Unexpected read") }
    func send(text: String, attachments: [String]) throws { XCTFail("Unexpected send") }
    func stop() {}
    func approve(requestId: String, decision: Decision) {}
    func leave() {}
}

@MainActor
final class ChatModelPickerTests: XCTestCase {
    private let computer = Computer(id: "device:1", name: "CNM", shape: "macbook", color: "#000000", kind: "device",
                                    status: .online, folders: ["home"], folderLabels: ["home": "Home"], registration: "one")
    private var place: Place { Place(cid: computer.id, folder: "home") }

    func testOnlyShowFolderContextWhenItDistinguishesChatsOrControlsTheDestination() {
        let home = ChatDirectory.Group(id: "home", chats: [])
        let other = ChatDirectory.Group(id: "other", chats: [])
        let single = ChatListLayout(computer, groups: [home], folder: "home")
        XCTAssertFalse(single.showFolderPicker)
        XCTAssertFalse(single.showGroupNames)
        var multiple = computer
        multiple.folders.append("other")
        let same = ChatListLayout(multiple, groups: [home], folder: "home")
        XCTAssertTrue(same.showFolderPicker)
        XCTAssertFalse(same.showGroupNames)
        XCTAssertTrue(ChatListLayout(multiple, groups: [home], folder: "other").showGroupNames)
        XCTAssertTrue(ChatListLayout(multiple, groups: [home, other], folder: "home").showGroupNames)
        XCTAssertTrue(ChatListLayout(multiple, groups: [], folder: nil).showFolderPicker)
    }

    func testCodexUsesTheSharedTemplateWithoutChangingItsIdentity() throws {
        let kind = AgentKind.codex
        XCTAssertEqual(kind.id, "codex")
        XCTAssertEqual(kind.name, "Codex")
        let mark = try XCTUnwrap(kind.artwork)
        XCTAssertTrue(mark.template)
        XCTAssertEqual(ProviderMark.resolve(" CLOUD-BYO-CODEX ")?.navigation, mark.navigation)
        let image = try XCTUnwrap(UIImage(named: mark.launcher))
        XCTAssertEqual(image.renderingMode, .alwaysTemplate)
        XCTAssertEqual(image.size.width, image.size.height)
        XCTAssertEqual(AgentKind(agentId: "alias").mark(iconKey: "codex").artwork?.launcher, mark.launcher)
    }

    func testShortLabelsKeepProviderDisambiguationAndTimeFallback() {
        XCTAssertEqual(chatModelHint("deepseek/deepseek-v4.1-flash"), "deepseek-v4.1-flash")
        XCTAssertEqual(chatModelHint("provider/model"), "provider/model")
        XCTAssertEqual(chatModelHint("Model A"), "Model A")
        XCTAssertEqual(ChatListLayout.timestamp(nil, fallback: "1h"), "1h")
        let now = Date()
        let time = ChatListLayout.timestamp(now.addingTimeInterval(-259200), fallback: "", now: now)
        XCTAssertFalse(time.isEmpty)
        XCTAssertFalse(time.contains("ago"))
    }

    private func load(_ picker: ServerAgentPicker, _ feed: ModelFeed) async {
        guard let location = AgentLocation(computer, folder: place.folder) else { return XCTFail("Missing grant") }
        picker.follow(at: location) { feed }
        feed.publish()
        let deadline = ContinuousClock.now + .seconds(2)
        while picker.loading && ContinuousClock.now < deadline { await Task.yield() }
        XCTAssertFalse(picker.loading)
    }

    func testDefaultSelectionAndLossOfAnExplicitModel() async throws {
        let picker = ServerAgentPicker()
        let feed = ModelFeed()
        await load(picker, feed)
        XCTAssertEqual(picker.choice?.provider, "pi")
        let codex = try XCTUnwrap(picker.agents.ready.first { $0.id == "codex" })
        picker.choose(codex)
        XCTAssertEqual(picker.choice?.model, "b")
        XCTAssertEqual(picker.choice?.effort, "low")
        picker.choose(codex, codex.models.first)
        XCTAssertNil(picker.choice?.effort)
        feed.publish()
        let deadline = ContinuousClock.now + .seconds(2)
        while !picker.needsSelection && ContinuousClock.now < deadline { await Task.yield() }
        XCTAssertTrue(picker.needsSelection)
        XCTAssertNil(picker.choice)
        picker.stop()
    }

    func testReplyUsesOriginalProviderWithoutChangingStarterOrSending() async throws {
        let store = AppStore.sample()
        store.signedIn = true
        store.directory.computers = [computer]
        let picker = store.workspace(computer.id).chats.draft.picker
        await load(picker, ModelFeed())
        let chat = ChatModel(id: "existing", c: computer.id, f: "home", a: "antigravity",
                             t: "Open Steam Store", tm: "", st: .done, sessionId: "saved")
        chat.replyDraft = "Keep me"
        let handle = ModelHandle()
        store.workspace(chat.c).chats.open[chat.id] = handle
        store.directory.setChats([chat])
        let agent = try XCTUnwrap(picker.agents.ready.first { $0.id == chat.a })
        let model = try XCTUnwrap(agent.models.first)
        func choose() -> Bool { store.chooseServerModel(chat, from: picker, model: model, effort: nil) }
        chat.st = .working
        XCTAssertFalse(choose())
        chat.st = .done
        chat.f = "other"
        XCTAssertFalse(choose())
        chat.f = "home"
        XCTAssertFalse(store.chooseServerModel(chat, from: picker, model: model, effort: "high"))
        XCTAssertNil(handle.provider)
        handle.accepted = false
        XCTAssertFalse(choose())
        XCTAssertNil(chat.model)
        handle.accepted = true
        XCTAssertTrue(choose())
        XCTAssertEqual(handle.provider, "antigravity")
        XCTAssertEqual(handle.model, "a")
        XCTAssertEqual(chat.replyModelLabel, "Model A")
        XCTAssertEqual(chat.sessionId, "saved")
        XCTAssertEqual(chat.replyDraft, "Keep me")
        XCTAssertEqual(picker.choice?.provider, "pi")
        XCTAssertEqual(picker.modelLabel, "Model B")
        picker.stop()
    }
}
