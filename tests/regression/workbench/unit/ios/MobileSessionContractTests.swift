import Foundation
import Testing
@testable import PuppyOne

@MainActor
struct MobileSessionContractTests {
    private func row(_ activity: SessionActivity?) -> SessionInfo {
        SessionInfo(id: "remote", computerId: "todo", title: "Remote", agentId: "codex", ownerName: nil,
                    updatedAt: "2026-12-14T00:00:00Z", shared: false, activity: activity)
    }

    @Test func coldDirectoryHintsCanAttractAttentionButNeverAuthorize() throws {
        let store = AppStore.sample()
        store.backendDidUpdateSessions(computerId: "todo", sessions: [row(.needsReview), row(.needsReview)])
        let chat = try #require(store.directory.chat("remote"))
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
        let draft = store.navigator.draft(for: "todo")
        draft.choose(target.id)
        draft.instruction = "Stay here"
        target.st = .done
        other.st = .working
        store.queueInstruction(draft, on: "todo")
        #expect(draft.instruction == "Stay here")
        #expect(draft.queuedChat == nil)
        #expect(draft.feedback != nil)
        #expect(store.directory.chatOrder == before)
        #expect(store.open.isEmpty)
        draft.choose(other.id)
        store.queueInstruction(draft, on: "mac")
        #expect(store.open.isEmpty)
        store.queueInstruction(draft, on: "todo")
        #expect(store.open[other.id] != nil)
        #expect(store.open[target.id] == nil)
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
        nav.draft(for: "todo").chat = "private"
        nav.draft(for: "todo").files = "README"
        nav.draft(for: "todo").instruction = "instruction"
        nav.openComputer("todo", tab: .files)
        nav.switchComputer(from: "todo", to: "mac")
        #expect(nav.draft(for: "mac").chat.isEmpty)
        #expect(nav.draft(for: "todo").chat == "private")
        #expect(store.directory.matchingComputers("to-do-list").map(\.id) == ["todo"])
        store.signOut()
        #expect(nav.draft(for: "todo").chat.isEmpty)
        #expect(nav.draft(for: "todo").instruction.isEmpty)
        #expect(nav.draft(for: "todo").files.isEmpty)
    }

    @Test func anExplicitGrantNeverFallsBackToAnotherFolder() {
        var computer = Computer(id: "device:1", name: "Own", shape: "macbook", color: "#000000", kind: "local",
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
