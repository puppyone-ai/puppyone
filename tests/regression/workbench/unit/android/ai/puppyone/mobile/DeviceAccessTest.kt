package ai.puppyone.mobile

import ai.puppyone.mobile.model.AccessInstallation
import ai.puppyone.mobile.model.AccessRow
import ai.puppyone.mobile.model.DeviceAccess
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withContext
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class DeviceAccessTest {
    private fun row(current: Boolean = false) = AccessRow("Laptop", "Mac", "001122", current)

    @Test fun staleConfirmationsAndCurrentDeviceCannotRemoveAccess() = runTest {
        var reads = 0
        var removals = 0
        val access = DeviceAccess(this) {
            reads++
            listOf(AccessInstallation(row(true)) { error("self") }, AccessInstallation(row()) { removals++ })
        }
        access.show()
        runCurrent()
        access.confirm(access.rows.first())
        val stale = access.rows.last()
        access.show()
        runCurrent()
        access.confirm(stale)
        val active = access.rows.last()
        access.confirm(active)
        access.confirm(active)
        access.show()
        runCurrent()
        assertEquals(3, reads)
        assertEquals(1, removals)
        assertNull(access.problem)
    }

    @Test fun reopenDuringRemovalDoesNotReplayAndRefreshesAfterCompletion() = runTest {
        var reads = 0
        var commands = 0
        val release = CompletableDeferred<Unit>()
        val access = DeviceAccess(this) {
            if (++reads == 1) listOf(AccessInstallation(row()) { commands++; release.await() }) else emptyList()
        }
        access.show()
        runCurrent()
        val row = access.rows.single()
        access.confirm(row)
        runCurrent()
        access.hide()
        access.show()
        access.confirm(row)
        assertTrue(access.busy)
        release.complete(Unit)
        runCurrent()
        assertEquals(1, commands)
        assertEquals(2, reads)
        assertTrue(access.rows.isEmpty())
        assertFalse(access.busy)
    }

    @Test fun resetFencesSlowReadsAndUnknownRemovalOnlyAllowsRefresh() = runTest {
        val release = CompletableDeferred<Unit>()
        var reads = 0
        var commands = 0
        val access = DeviceAccess(this) {
            if (++reads == 1) withContext(NonCancellable) { release.await() }
            listOf(AccessInstallation(row()) { commands++; error("unknown") })
        }
        access.show()
        runCurrent()
        access.reset()
        release.complete(Unit)
        runCurrent()
        assertFalse(access.visible)
        assertTrue(access.rows.isEmpty())
        access.show()
        runCurrent()
        val selected = access.rows.single()
        access.confirm(selected)
        runCurrent()
        assertEquals("unknown", access.problem?.message)
        assertTrue(access.rows.isEmpty())
        access.confirm(selected)
        access.show()
        runCurrent()
        assertEquals(1, commands)
        assertNull(access.problem)
        access.hide()
        assertTrue(access.rows.isEmpty())
    }
}
