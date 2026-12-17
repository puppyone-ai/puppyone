import Foundation
import Testing
@testable import PuppyOne

/// The computer page and the chat as the phone shows them: an idle computer is just its name, a computer is its
/// chats, its files and (a cloud computer's) screen as tabs with Settings apart, and a chat puts a time above a
/// turn only when the day changes or after a long pause.
@MainActor
struct ComputerPageAndChatTests {
    @Test func anIdleComputerIsJustItsName() {
        let store = AppStore.sample()
        let idle = store.directory.computers.filter { store.directory.presence[$0.id]?.tone == .on }
        #expect(!idle.isEmpty)
        for c in idle {
            #expect(store.directory.presence[c.id]?.text == "", "\(c.name) should show no 'Cloud computer' line")
        }
        // A computer with something going on still says what.
        #expect(store.directory.presence["todo"]?.text.isEmpty == false)
    }

    @Test func aComputerIsChatsFilesAndScreenWithSettingsApart() throws {
        let store = AppStore.sample()
        let firstCloud = store.directory.computers.first { $0.isCloud }
        let cloud = try #require(firstCloud)
        #expect(ComputerTab.tabs(for: cloud) == [.chats, .files, .screen])
        if let own = store.directory.computers.first(where: { !$0.isCloud }) {
            #expect(ComputerTab.tabs(for: own) == [.chats, .files])
        }
        // Settings is its own page, and belongs to its computer.
        #expect(Route.computerSettings(cloud.id).computerId == cloud.id)
        // History is its own page, opened from the top of Files, and belongs to its computer.
        #expect(Route.history(cloud.id).computerId == cloud.id)
    }

    @Test func aTimeGoesAboveTheFirstTurnANewDayAndALongPause() throws {
        let calendar = Calendar.current
        let now = try #require(calendar.date(bySettingHour: 12, minute: 0, second: 0, of: .now))
        let halfHourBefore = now.addingTimeInterval(-30 * 60)
        let morning = try #require(calendar.date(bySettingHour: 9, minute: 0, second: 0, of: now))
        let yesterday = try #require(calendar.date(byAdding: .day, value: -1, to: now))

        #expect(Turn.stamp(for: nil, after: nil, now: now) == nil)
        #expect(Turn.stamp(for: now, after: nil, now: now) != nil)
        #expect(Turn.stamp(for: now, after: halfHourBefore, now: now) == nil)
        #expect(Turn.stamp(for: now, after: morning, now: now) != nil)
        #expect(Turn.stamp(for: now, after: yesterday, now: now) != nil)
        #expect(Turn.stamp(for: yesterday, after: nil, now: now)?.hasPrefix("Yesterday") == true)
    }
}
