import XCTest
@testable import PuppyOne

final class OrganizationSelectionTests: XCTestCase {
    @MainActor
    func testOnlyTheProblemCodeDecidesWhetherThePlanIsFull() {
        let generic = ComputerCreation.Failure(MobileError.Creation(
            problem: .permissionDenied, reason: "Your plan has no room for another cloud computer."
        ))
        let limited = ComputerCreation.Failure(MobileError.Creation(
            problem: .projectLimitReached, reason: "已达到云电脑数量上限。"
        ))
        XCTAssertEqual(generic.problem, .permissionDenied)
        XCTAssertEqual(limited.problem, .projectLimitReached)
        XCTAssertEqual(limited.message, "已达到云电脑数量上限。")
    }

    @MainActor
    func testOnlyExplicitTapsBeginCreationAndBackNavigationRetiresTheAttempt() async throws {
        let suite = "creation-\(UUID())"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let store = AppStore(backend: SampleBackend(), preferences: Preferences(defaults: defaults))
        store.navigator.path = [.newComputer]
        let form = ComputerCreation()
        form.begin(in: store, name: "Lab", shape: "imacg3", color: "#5D7D9C")
        let first = try XCTUnwrap(form.submitting)
        form.begin(in: store, name: "Other", shape: "other", color: "red")
        XCTAssertEqual(form.submitting?.operation, first.operation)
        let before = store.directory.computers.count
        store.navigator.path = []
        let id = await form.submit(first, in: store)
        XCTAssertNil(id)
        form.finish(first, computerId: nil, in: store)
        form.directoryChanged(removedComputer: true, selectionAvailable: true)
        XCTAssertNil(form.submitting)
        XCTAssertEqual(store.directory.computers.count, before)
        XCTAssertEqual(form.held?.operation, first.operation)
        form.begin(in: store, name: "Lab", shape: "imacg3", color: "#5D7D9C")
        XCTAssertEqual(form.submitting?.operation, first.operation)
    }

    func testCreationKeepsTheChosenOrganizationWhenNamesMatch() {
        let a = SpaceInfo(id: "a", name: "Design", isDefault: true, canCreateProjects: true)
        var b = SpaceInfo(id: "b", name: "Design", isDefault: false, canCreateProjects: true)
        XCTAssertNil(creationOptions(spaces: [a, b], selectedId: nil).selected)
        XCTAssertEqual(creationOptions(spaces: [a, b], selectedId: "b").selected, b)
        XCTAssertNil(creationOptions(spaces: [a], selectedId: "b").selected)
        XCTAssertTrue(creationOptions(spaces: [a, a], selectedId: "a").choices.isEmpty)
        b.canCreateProjects = false
        XCTAssertNil(creationOptions(spaces: [a, b], selectedId: "b").selected)
        XCTAssertEqual(creationOptions(spaces: [a], selectedId: nil).selected, a)
    }
}
