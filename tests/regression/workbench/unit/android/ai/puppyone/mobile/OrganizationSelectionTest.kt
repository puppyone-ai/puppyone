package ai.puppyone.mobile

import ai.puppyone.mobile.model.creationDestination
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.po_mobile.SpaceInfo

class OrganizationSelectionTest {
    @Test fun creationUsesStableMembershipAndStopsAfterRevocation() {
        val a = SpaceInfo("a", "Design", true, true)
        val b = SpaceInfo("b", "Design", false, true)
        assertNull(listOf(a, b).creationDestination(null))
        assertEquals(b, listOf(a, b).creationDestination("b"))
        assertNull(listOf(a).creationDestination("b"))
        assertNull(listOf(a, b.copy(canCreateProjects = false)).creationDestination("b"))
        assertEquals(a, listOf(a).creationDestination(null))
    }
}
