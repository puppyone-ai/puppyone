import Foundation
import Testing
@testable import PuppyOne

@MainActor
struct MobileSessionContractTests {
    private func row(_ activity: SessionActivity?) -> SessionInfo {
        SessionInfo(id: "remote", computerId: "todo", title: "Remote", agentId: "codex", ownerName: nil,
                    updatedAt: "2026-12-14T00:00:00Z", shared: false, activity: activity)
    }

    @Test func pickerRendersCoreShapesAndSuggestsAnUnusedName() throws {
        let catalog = ShapeCatalog.load()
        let first = suggestAppearance(cloud: [])
        let shape = try #require(first.shapes.first)
        let mark = try #require(catalog.shapes[shape])
        #expect(mark.nick == first.names[shape])
        #expect(!first.shapes.contains("macbook"))
        #expect(catalog.quietColors.contains(first.color))
        let next = suggestAppearance(cloud: [
            AppearanceInUse(shape: shape, color: first.color.lowercased(), name: mark.nick.uppercased()),
        ])
        #expect(!next.shapes.contains(shape))
        #expect(next.names[shape] == mark.nick + " 2")
        #expect(next.color != first.color)
    }

    @Test func coldDirectoryHintsCanAttractAttentionButNeverAuthorize() throws {
        let store = AppStore.sample()
        store.backendDidUpdateSessions(computerId: "todo", sessions: [row(.needsReview), row(.needsReview)])
        let chat = try #require(store.directory.chats(on: "todo").first { $0.sessionId == "remote" })
        #expect(store.directory.presence["todo"]?.tone == .need)
        #expect(store.asks.contains { $0 === chat })
        #expect(!store.canDecide(chat.id))
        #expect(chat.approvalId == nil)
        store.backendDidUpdateSessions(computerId: "todo", sessions: [row(.working)])
        #expect(chat.st == .working)
        #expect(store.recipients(on: "todo").isEmpty)
        store.backendDidUpdateSessions(computerId: "todo", sessions: [row(nil)])
        #expect(chat.st == .done)
        #expect(!store.asks.contains { $0 === chat })
    }

    @Test func overlappingServerIDsAreScopedAndRevocationRemovesEvenAnOpenRoute() throws {
        let store = AppStore.sample()
        var second = row(nil)
        second.computerId = "second"
        var copy = try #require(store.directory.computer("todo"))
        copy.id = second.computerId
        store.directory.computers.append(copy)
        store.backendDidUpdateSessions(computerId: "todo", sessions: [row(nil)])
        store.backendDidUpdateSessions(computerId: copy.id, sessions: [second])
        let one = try #require(store.directory.chats(on: "todo").first { $0.sessionId == "remote" })
        let two = try #require(store.directory.chats(on: copy.id).first { $0.sessionId == "remote" })
        #expect(one.id != two.id)
        #expect(one.id != "remote")
        one.replyDraft = "My reply"
        store.backendDidUpdateSessions(computerId: "todo", sessions: [], status: .partial)
        #expect(store.directory.chat(one.id) === one)
        store.backendDidUpdateSessions(computerId: "todo", sessions: [], status: .complete)
        #expect(store.directory.chat(one.id)?.replyDraft == "My reply")
        store.navigator.path = [.computer("todo"), .chat(one.id)]
        store.backendDidUpdateSessions(computerId: "todo", sessions: [], status: .denied)
        #expect(store.directory.chat(one.id) == nil)
        #expect(store.navigator.path == [.computer("todo")])
        #expect(store.directory.chat(two.id) === two)
    }

    @Test func replacementWithIdenticalDisplayValuesStillRetiresTheOldWorkspace() throws {
        let store = AppStore.sample()
        var computer = try #require(store.directory.computer("todo"))
        computer.target = MachineTarget(id: computer.id, kind: .cloud, admission: "first")
        store.backendDidUpdateComputers([computer], spaces: [], loadState: .ready)
        store.backendDidUpdateSessions(computerId: computer.id, sessions: [row(nil)])
        let old = try #require(store.directory.chats(on: computer.id).first)
        let before = store.workspace(computer.id)
        store.navigator.path = [.computer(computer.id), .chat(old.id)]
        computer.target = MachineTarget(id: computer.id, kind: .cloud, admission: "second")
        store.backendDidUpdateComputers([computer], spaces: [], loadState: .ready)
        store.backendDidUpdateSessions(computerId: computer.id, sessions: [row(nil)])
        let new = try #require(store.directory.chats(on: computer.id).first)
        #expect(store.workspace(computer.id) !== before)
        #expect(store.directory.chat(old.id) == nil)
        #expect(old.id != new.id)
        #expect(new.admission == "second")
        #expect(store.navigator.path.isEmpty)
    }

    @Test func aLateReadCannotReplaceAnotherFolderOrNewerRequest() {
        let chats = AppStore.sample().workspace("todo").chats
        let first = chats.beginHistoryRead("a")
        let other = chats.beginHistoryRead("b")
        let second = chats.beginHistoryRead("a")
        chats.endHistoryRead(first, folder: "a")
        #expect(!chats.ownsHistoryRead(first, folder: "a"))
        #expect(chats.ownsHistoryRead(second, folder: "a"))
        #expect(chats.ownsHistoryRead(other, folder: "b"))
        chats.shutdown()
        #expect(!chats.ownsHistoryRead(second, folder: "a"))
    }

    @Test func directoryDoesNotClobberAnOpenApproval() {
        let chat = ChatModel(session: row(nil))
        chat.st = .approval
        chat.approvalId = "request-a"
        chat.update(fromSession: row(.working), isOpen: true, computerName: "Todo")
        #expect(chat.st == .approval)
        #expect(chat.approvalId == "request-a")
        chat.update(fromSession: row(nil), isOpen: false, computerName: "Todo")
        #expect(chat.st == .done)
        #expect(chat.approvalId == nil)
    }

    @Test func screenNeverRedirectsAnInstructionOrMakesAChatOnFailure() throws {
        let store = AppStore.sample()
        let target = try #require(store.directory.chat("c2"))
        let other = try #require(store.directory.chat("c1"))
        let before = store.directory.chatOrder
        let draft = store.workspace("todo").chats.draft
        draft.choose(target.id)
        draft.instruction = "Stay here"
        target.st = .done
        other.st = .working
        store.queueInstruction(draft, on: "todo")
        #expect(draft.instruction == "Stay here")
        #expect(draft.queuedChat == nil)
        #expect(draft.feedback != nil)
        #expect(store.directory.chatOrder == before)
        #expect(store.workspace("todo").chats.open.isEmpty)
        draft.choose(other.id)
        store.queueInstruction(draft, on: "mac")
        #expect(store.workspace("todo").chats.open.isEmpty)
        store.queueInstruction(draft, on: "todo")
        #expect(store.workspace("todo").chats.open[other.id] != nil)
        #expect(store.workspace("todo").chats.open[target.id] == nil)
        #expect(draft.queuedChat == other.id)
    }

    @Test func inputRequiresALiveScreenAndIsRevokedOnClose() {
        for state in [ScreenState.asleep, .off, .opening(stage: ""), .planRequired, .unavailable,
                      .noDesktop(pending: true), .failed(message: "network"), .live(width: 0, height: 0)] {
            #expect(!ScreenStatus(state).live)
            #expect(ScreenStatus(state).resolution == nil)
        }
        let store = AppStore.sample()
        let feed = store.ensureScreen("todo")
        feed.state = .live(width: 1024, height: 768)
        #expect(ScreenStatus(feed.state).resolution == "1024 × 768")
        store.toggleInput("todo")
        #expect(store.inputEnabled("todo"))
        feed.close()
        #expect(!store.inputEnabled("todo"))
        #expect(!ScreenStatus(feed.state).live)
        store.toggleInput("bondi")
        #expect(!store.inputEnabled("bondi"))
    }

    @Test func retiredScreenCannotRegainInputOrLeakAKeyboardDraft() {
        let store = AppStore.sample()
        let workspace = store.workspace("todo")
        let previous = workspace.ensureScreen()
        previous.enableInput(remote: false)
        previous.keyboardDraft = "pending"
        workspace.closeScreen()
        let replacement = workspace.ensureScreen()
        previous.detach()
        previous.enableInput(remote: false)
        #expect(previous !== replacement)
        #expect(!previous.inputEnabled)
        #expect(previous.keyboardDraft.isEmpty)
        #expect(previous.poster == nil)
        #expect(store.screenFeed("todo") === replacement)
    }

    @Test func remoteInputIsIsolatedAndRevocationReleasesDrag() {
        let store = AppStore.sample()
        let feed = store.ensureScreen("todo")
        let chat = store.workspace("todo").chats.draft
        chat.instruction = "Agent draft"
        feed.perform(.beginDrag)
        #expect(!feed.pointer.dragging)
        store.toggleInput("todo")
        feed.keyboardDraft = "你好 PuppyOne"
        feed.submitText()
        #expect(feed.keyboardDraft.isEmpty)
        #expect(chat.instruction == "Agent draft")
        feed.perform(.beginDrag)
        #expect(feed.pointer.dragging)
        feed.keyboardDraft = "未提交"
        store.releaseInput()
        #expect(!feed.pointer.dragging)
        #expect(feed.keyboardDraft.isEmpty)
        #expect(chat.instruction == "Agent draft")
    }

    @Test func aLateCompletionCannotStealNavigationEvenAfterReturningToNew() {
        let nav = Navigator()
        nav.path = [.newComputer]
        let old = nav.beginCreation("old")
        nav.path = [.computer("mac")]
        nav.path = [.newComputer]
        nav.finishCreation("late", operation: "old", revision: old)
        #expect(nav.path == [.newComputer])
        let current = nav.beginCreation("next")
        nav.finishCreation("ok", operation: "next", revision: current)
        #expect(nav.path == [.computer("ok")])
    }

    @Test func draftsAreScopedToOneComputerAndClearedOnSignOut() {
        let store = AppStore.sample()
        let nav = store.navigator
        store.workspace("todo").chats.draft.chat = "private"
        store.workspace("todo").files.query = "README"
        store.workspace("todo").chats.draft.instruction = "instruction"
        nav.openComputer("todo", tab: .files)
        nav.switchComputer(from: "todo", to: "mac")
        #expect(store.workspace("mac").chats.draft.chat.isEmpty)
        #expect(store.workspace("todo").chats.draft.chat == "private")
        #expect(store.directory.matchingComputers("to-do-list").map(\.id) == ["todo"])
        store.signOut()
        #expect(store.workspace("todo").chats.draft.chat.isEmpty)
        #expect(store.workspace("todo").chats.draft.instruction.isEmpty)
        #expect(store.workspace("todo").files.query.isEmpty)
    }

    @Test func providerIdentityDoesNotDependOnTheBundledMarks() {
        let custom = AgentKind(agentId: "acp-claude-experimental")
        #expect(custom.rawValue == "acp-claude-experimental")
        #expect(custom.artwork == nil)
        #expect(custom != .claude && custom != .puppy)
        #expect(AgentKind(agentId: "github-copilot").rawValue == "github-copilot")
    }

    @Test func chatMarksResolveDesktopAssetsWithoutChangingTheBinding() {
        for key in ["antigravity", "google-antigravity", "copilot", "github-copilot", "gemini", "cursor", "opencode-native", "workbuddy-china", "pi", "hermes"] {
            let kind = AgentKind(agentId: key)
            #expect(kind.artwork != nil, "Missing mark: \(key)")
            #expect(kind.rawValue == key)
        }
        let agy = AgentKind(agentId: "antigravity")
        #expect(agy.name == "Antigravity")
        #expect(agy.mark(iconKey: "unknown").artwork?.launcher == "agent-antigravity")
        #expect(AgentKind(agentId: "custom").mark(iconKey: "antigravity") == agy)
    }

    @Test func personalPickerSeparatesExplicitCliAuthenticationFromAvailability() {
        func row(_ id: String, _ state: ServerAgentState) -> ServerAgent {
            ServerAgent(id: id, label: id, iconKey: nil, state: state, models: [], modes: [])
        }
        let rows = ServerMenuRows([row("missing", .notInstalled), row("signed-out", .signInRequired),
                                 row("antigravity", .ready), row("unknown", .detected), row("broken", .unavailable)])
        #expect(rows.ready.map(\.id) == ["antigravity"])
        #expect(rows.needsAuth == ["signed-out"])
        let fresh = ServerMenuRows([row("signed-out", .ready)])
        #expect(fresh.needsAuth.isEmpty)
        #expect(fresh.ready.map(\.id) == ["signed-out"])
    }

    @Test func personalScreenWithoutFoldersIsVisibleButDoesNotGrantChatOrFiles() throws {
        let personal = PersonalDirectory()
        let device = PersonalComputerInfo(target: MachineTarget(id: "1", kind: .device, admission: "grant"),
                                          registration: "reg", entryFolder: nil, name: "Work", online: true, paused: false,
                                          platform: "windows", lastSeenAt: nil, folders: [])
        personal.apply(MachineSnapshot(cloud: [], personal: [device], personalIssue: nil, personalLoaded: true))
        let c = try #require(personal.computers.first)
        #expect(c.noPaths)
        #expect(c.status == .online)
        #expect(!c.canStartChat)
        #expect(!c.canSend(in: nil))
        #expect(ComputerTab.tabs(for: c).contains(.screen))
        #expect(throws: MobileError.self) { try personal.agentFolder(device.target, nil, admission: "expired") }
    }

    @Test func losingAgentAccessLeavesIndependentFileNavigationIntact() {
        let store = AppStore.sample()
        var computer = Computer(id: "opaque", name: "Work", shape: "macbook", color: "#000000", kind: "device",
                                status: .online, folders: ["folder"])
        computer.target = MachineTarget(id: computer.id, kind: .device, admission: "device")
        computer.readAdmissions = ["folder": "read"]
        computer.writeAdmissions = ["folder": "write"]
        computer.agentAdmissions = ["folder": "agent"]
        computer.folderLabels = ["folder": "Shared"]
        store.directory.computers = [computer]
        let id = store.newChat(on: computer.id, folder: "folder", agent: .codex, model: nil, text: "")
        #expect(store.directory.chat(id)?.admission == "agent")
        let route = Route.file(computer.id, ["folder", "note.md"])
        store.navigator.path = [.computer(computer.id), route]
        computer.folders = []
        computer.agentAdmissions = [:]
        store.backendDidUpdateComputers([computer], spaces: [], loadState: .ready)
        #expect(store.directory.chat(id) == nil)
        #expect(store.navigator.path.last == route)
        computer.readAdmissions = ["folder": "renewed-read"]
        store.backendDidUpdateComputers([computer], spaces: [], loadState: .ready)
        #expect(store.navigator.path.last == .computer(computer.id))
    }

    @Test func revokingAPathDoesNotRemoveAnOnlineScreenOrRedirectADraft() {
        let store = AppStore.sample()
        var c = Computer(id: "device:1", name: "Work", shape: "macbook", color: "#000000", kind: "device",
                         status: .online, folders: ["first"])
        c.folderLabels = ["first": "Notes"]
        store.directory.computers = [c]
        store.navigator.openComputer(c.id, tab: .screen)
        store.workspace(c.id).chats.draft.chat = "old draft"
        c.folders = ["other"]
        c.folderLabels = ["other": "Notes"]
        store.reconcilePlaces([c])
        #expect(store.navigator.currentComputer == c.id)
        #expect(store.navigator.computerTab[c.id] == .screen)
        #expect(store.workspace(c.id).chats.draft.chat.isEmpty)
        #expect(c.validFolder(store.workspace(c.id).chats.draft.folder) == nil)
    }

    @Test func annexBSeparatesBothStartCodeSizes() {
        let bytes = Data([0, 0, 0, 1, 103, 2, 0, 0, 1, 104, 7, 0, 0, 0, 1, 101])
        #expect(VideoDecoder.units(bytes) == [Data([103, 2]), Data([104, 7]), Data([101])])
        #expect(VideoDecoder.units(Data([0, 0, 1])).isEmpty)
    }

    @Test func videoToolboxRejectsQueuedLandscapeFramesAfterSwitchingToPortrait() throws {
        // The same self-generated grey IDR frames as the Android MediaCodec test.
        let landscape = try #require(Data(base64Encoded: "AAAAAWdCwArcMEbAWyAAAAMAIAAAAwBR4kTwAAAAAWjOD8gAAAABZYiEBL///w9FAAEaXycnJycnJycnJycnXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXgA=="))
        let portrait = try #require(Data(base64Encoded: "AAAAAWdCwArcIGbAWyAAAAMAIAAAAwBR4kTwAAAAAWjOD8gAAAABZYiEBL///w9FAAEaXycnJycnJyddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddeA"))
        let decoder = VideoDecoder()
        let first = try #require(decoder.image(landscape, generation: 1))
        #expect(first.width == 192 && first.height == 128)
        let second = try #require(decoder.image(portrait, generation: 2))
        #expect(second.width == 128 && second.height == 192)
        #expect(decoder.image(landscape, generation: 1) == nil)
    }

    @Test func anExplicitGrantNeverFallsBackToAnotherFolder() {
        var computer = Computer(id: "device:1", name: "Own", shape: "macbook", color: "#000000", kind: "device",
                                status: .online, folders: ["A", "B"])
        #expect(computer.validFolder(nil) == nil)
        #expect(computer.canSend(in: "A"))
        computer.folders = ["B"]
        #expect(computer.validFolder("A") == nil)
        #expect(!computer.canSend(in: "A"))
        #expect(!computer.canSend(in: "B/subpath"))
        #expect(computer.validFolder(nil) == "B")
        computer.status = .offline
        #expect(!computer.canSend(in: "B"))
    }
}
