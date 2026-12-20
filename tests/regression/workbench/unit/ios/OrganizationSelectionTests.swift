import XCTest
@testable import PuppyOne

final class OrganizationSelectionTests: XCTestCase {
    func testCreationKeepsTheChosenOrganizationWhenNamesMatch() {
        let a = SpaceInfo(id: "a", name: "Design", isDefault: true, canCreateProjects: true)
        var b = SpaceInfo(id: "b", name: "Design", isDefault: false, canCreateProjects: true)
        XCTAssertNil([a, b].creationDestination(nil))
        XCTAssertEqual([a, b].creationDestination("b"), b)
        XCTAssertNil([a].creationDestination("b"))
        b.canCreateProjects = false
        XCTAssertNil([a, b].creationDestination("b"))
        XCTAssertEqual([a].creationDestination(nil), a)
    }
}
