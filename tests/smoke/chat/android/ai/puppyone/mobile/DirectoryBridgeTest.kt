package ai.puppyone.mobile

import org.junit.Assert.*
import org.junit.Test
import uniffi.po_mobile.DirectoryStatus
import uniffi.po_mobile.ListedSession
import uniffi.po_mobile.SessionAnchor
import uniffi.po_mobile.prepareCloudCreation
import uniffi.po_mobile.reconcileChatDirectory

/** Runs against the packaged Rust library on the device. No network or account required. */
class DirectoryBridgeTest {
    @Test fun stableRowsAreScopedToAnAdmissionAndIndependentOfSessionSpelling() {
        val saved = SessionAnchor("row", "one", "new-会话", true, false)
        val draft = SessionAnchor("new-会话", "one", null, false, true)
        val rows = listOf(ListedSession("c", "new-会话"), ListedSession("wrong", "other"))
        fun plan(scope: String, status: DirectoryStatus) =
            reconcileChatDirectory("c", scope, listOf(saved, draft), rows, status)
        val same = plan("one", DirectoryStatus.COMPLETE)
        assertEquals(listOf(draft.localId, saved.localId), same.map { it.localId })
        assertNull(same.first().index)
        assertEquals(0u, same.last().index)
        assertTrue(same.last().open)
        val next = plan("two", DirectoryStatus.PARTIAL).single()
        assertFalse(next.open)
        assertNotEquals(saved.localId, next.localId)
        assertEquals(draft.localId, plan("one", DirectoryStatus.DENIED).single().localId)
    }

    @Test fun creationRetryIsStableOnlyForTheSameOrganizationAndParameters() {
        val first = prepareCloudCreation(null, "org", " Work ", "macbook", "#667780")
        val retry = prepareCloudCreation(first, "org", "Work", "macbook", "#667780")
        assertEquals(first.operation, retry.operation)
        assertNotEquals(first.operation, prepareCloudCreation(first, "other", "Work", "macbook", "#667780").operation)
    }
}
