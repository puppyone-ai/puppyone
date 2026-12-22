import Foundation
import Testing
@testable import PuppyOne

/// Home and a computer's page: a computer opens on its chats unless asked for another tab, comes back to the
/// same page rather than stacking a second one, switches computers in place, and the app opens where the person
/// left off (never on a tab that would wake a computer). Beside Back, the count of chats waiting elsewhere.
@MainActor
struct HomeAndPlacesTests {
    @Test func aComputerOpensOnItsChatsAndComesBackRatherThanStacking() {
        let nav = Navigator()
        nav.openComputer("todo")
        #expect(nav.path == [.computer("todo")])
        #expect(nav.computerTab["todo"] == .chats)

        // Show in Files from one of its chats: back to the same page, on Files.
        nav.path.append(.chat("c1"))
        nav.openComputer("todo", tab: .files)
        #expect(nav.path == [.computer("todo")])
        #expect(nav.computerTab["todo"] == .files)

        // Not in the stack (a chat opened from Home): on top.
        nav.path = [.chat("c3")]
        nav.openComputer("mac", tab: .files)
        #expect(nav.path == [.chat("c3"), .computer("mac")])
    }

    @Test func filesBackConsumesOneComponentAndRejectsStaleGestures() {
        let store = AppStore.sample()
        let nav = store.navigator
        let host = "device:windows"
        let nested = ["grant-id", "notes"]
        nav.openComputer(host, tab: .files)
        nav.showFolder(nested, on: host)
        store.workspace(host).files.query = ".md"
        store.workspace(host).chats.draft.chat = "draft"
        nav.showFolder(["workspace"], on: "todo")
        nav.upOneFolder(on: host, from: nested)
        nav.upOneFolder(on: host, from: nested)
        #expect(nav.filesPath[host] == ["grant-id"])
        #expect(store.workspace(host).files.query.isEmpty)
        #expect(store.workspace(host).chats.draft.chat == "draft")
        #expect(nav.filesPath["todo"] == ["workspace"])
        nav.computerTab[host] = .chats
        nav.upOneFolder(on: host, from: ["grant-id"])
        #expect(nav.filesPath[host] == ["grant-id"])
        nav.computerTab[host] = .files
        nav.upOneFolder(on: host, from: ["grant-id"])
        nav.upOneFolder(on: host, from: [])
        #expect(nav.filesPath[host] == [])
        #expect(nav.path == [.computer(host)])
    }

    @Test func switchingComputersReplacesThePageAndLandsOnChats() {
        let nav = Navigator()
        nav.openComputer("todo", tab: .screen)
        nav.path.append(.file("todo", ["README.md"]))
        nav.computerTab["mac"] = .files

        nav.switchComputer(from: "todo", to: "mac")
        #expect(nav.path == [.computer("mac")], "Back from the other computer must still go Home")
        #expect(nav.computerTab["mac"] == .chats, "Switching must not land on a tab that wakes the computer")
        #expect(nav.currentComputer == "mac")

        nav.switchComputer(from: "mac", to: "mac")
        #expect(nav.path == [.computer("mac")])
    }

    @Test func theAppOpensWhereThePersonLeftOff() throws {
        let (defaults, done) = try isolatedDefaults()
        defer { done() }

        let first = AppStore(backend: SampleBackend(), preferences: Preferences(defaults: defaults))
        first.navigator.path = [.computer("mac"), .chat("c3")]
        first.rememberPlace()
        #expect(Preferences(defaults: defaults).lastComputer == "mac")

        let next = AppStore(backend: SampleBackend(), preferences: Preferences(defaults: defaults))
        next.restorePlace()
        #expect(next.navigator.path == [.computer("mac")])
        #expect(next.navigator.computerTab["mac"] == .chats)

        // Once per launch: going Home afterwards stays Home.
        next.navigator.path = []
        next.restorePlace()
        #expect(next.navigator.path.isEmpty)

        // Left on Home: Home next time.
        next.rememberPlace()
        let third = AppStore(backend: SampleBackend(), preferences: Preferences(defaults: defaults))
        third.restorePlace()
        #expect(third.navigator.path.isEmpty)
    }

    @Test func aComputerThatIsGoneIsNotOpenedAndSigningOutForgetsThePlace() throws {
        let (defaults, done) = try isolatedDefaults()
        defer { done() }
        Preferences(defaults: defaults).lastComputer = "gone"

        let store = AppStore(backend: SampleBackend(), preferences: Preferences(defaults: defaults))
        store.restorePlace()
        #expect(store.navigator.path.isEmpty)
        #expect(Preferences(defaults: defaults).lastComputer == nil)

        store.navigator.path = [.computer("todo")]
        store.rememberPlace()
        store.backendDidUpdateAccount(AccountInfo(state: .signedOut, email: nil, error: nil), signedIn: false)
        #expect(Preferences(defaults: defaults).lastComputer == nil)
    }

    @Test func homeListsEveryAskAndAComputerCountsTheOnesElsewhere() throws {
        let store = AppStore.sample()
        let asks = store.asks
        #expect(!asks.isEmpty)
        #expect(asks.allSatisfy { $0.st == .approval })
        for c in store.directory.computers {
            let here = asks.filter { $0.c == c.id }.count
            #expect(store.asks(otherThan: c.id) == asks.count - here, "\(c.name)")
        }
    }

    @Test func loadingBelongsToTheGridAndNeverReplacesKnownComputers() {
        let store = AppStore.sample()
        let computers = store.directory.computers
        store.backendDidUpdateComputers([], spaces: [], loadState: .loading)
        #expect(store.loadingFirstComputers)
        store.backendDidUpdateComputers([], spaces: [], loadState: .ready)
        #expect(!store.loadingFirstComputers)
        store.backendDidUpdateComputers(computers, spaces: [], loadState: .loading)
        #expect(!store.loadingFirstComputers)
        store.didChangeSessionLoading("todo", loading: true)
        store.didChangeSessionLoading("bondi", loading: true)
        store.didChangeSessionLoading("todo", loading: false)
        #expect(store.directory.loadingSessions == ["bondi"])
        #expect(store.directory.computers == computers)
        store.backendDidUpdateComputers(computers.filter { $0.id != "bondi" }, spaces: [], loadState: .ready)
        store.didChangeSessionLoading("bondi", loading: true)
        #expect(store.directory.loadingSessions.isEmpty)
        store.didChangeSessionLoading("todo", loading: true)
        store.directory.reset()
        #expect(store.directory.loadingSessions.isEmpty)
    }

    @Test func chatFolderRemembersChoiceAndFileTilesUseDesktopKinds() {
        let store = AppStore.sample()
        let draft = store.workspace("todo").chats.draft
        draft.folder = "notes"
        #expect(store.workspace("todo").chats.draft.folder == "notes")
        store.signOut()
        #expect(store.workspace("todo").chats.draft.folder == nil)
        for kind in ["folder", "markdown", "context-map", "spreadsheet", "code", "pdf"] {
            #expect(FileTile.kinds.contains(kind))
        }
    }

    private func isolatedDefaults() throws -> (UserDefaults, () -> Void) {
        let suite = "ai.puppyone.mobile.tests.places.\(UUID().uuidString)"
        let defaults = try #require(UserDefaults(suiteName: suite))
        return (defaults, { defaults.removePersistentDomain(forName: suite) })
    }
}
