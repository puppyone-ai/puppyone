package ai.puppyone.mobile

import ai.puppyone.mobile.model.AgentUpdate
import ai.puppyone.mobile.model.AgentUpdates
import ai.puppyone.mobile.model.Computer
import ai.puppyone.mobile.model.ServerPicker
import ai.puppyone.mobile.model.Status
import ai.puppyone.mobile.model.agentLocation
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withContext
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.po_mobile.ComputerKind
import uniffi.po_mobile.MachineTarget
import uniffi.po_mobile.ServerAgent
import uniffi.po_mobile.ServerAgentChoice
import uniffi.po_mobile.ServerAgentState
import uniffi.po_mobile.ServerDraft

@OptIn(ExperimentalCoroutinesApi::class)
class ServerPickerTest {
    private val first = ServerAgent("p", "Provider", null, ServerAgentState.READY, emptyList(), listOf("plan"))
    private val second = first.copy(id = "q", label = "Other")
    private val listed = first.copy(id = "sign-in", label = "Locked", state = ServerAgentState.SIGN_IN_REQUIRED)
    private fun update(agent: ServerAgent) = AgentUpdate(listOf(first, second, listed),
        ServerDraft(ServerAgentChoice(agent.id, null, null, null), false))

    @Test fun onlyAgentAuthorityAffectsCatalogIdentity() {
        val host = Computer("opaque", "Host", "macbook", "#111111", "device", Status.ONLINE,
            null, null, null, null, listOf("folder"), registration = "reg",
            target = MachineTarget("opaque", ComputerKind.DEVICE, "peer"),
            agentAdmissions = mapOf("folder" to "first"))
        val scope = host.agentLocation("folder")
        assertEquals(scope, host.copy(name = "renamed", readAdmissions = mapOf("folder" to "read")).agentLocation("folder"))
        assertNotEquals(scope, host.copy(agentAdmissions = mapOf("folder" to "next")).agentLocation("folder"))
        assertNull(host.copy(agentAdmissions = emptyMap()).agentLocation("folder"))
        assertNull(host.copy(paused = true).agentLocation("folder"))
    }

    @Test fun refreshReleasesOldFeedAndFencesNonCancellableCompletions() = runTest {
        val firstResult = CompletableDeferred<AgentUpdate>()
        var closes = 0
        var current = true
        val picker = ServerPicker(this, { current }) { refresh ->
            object : AgentUpdates {
                var delivered = false
                override suspend fun next(selection: () -> ServerDraft): AgentUpdate {
                    if (!refresh) return withContext(NonCancellable) { firstResult.await() }
                    if (delivered) kotlinx.coroutines.awaitCancellation()
                    delivered = true
                    return update(second)
                }
                override fun close() { closes++ }
            }
        }
        picker.start()
        runCurrent()
        picker.start(refresh = true)
        runCurrent()
        assertEquals(1, closes)
        firstResult.complete(update(first))
        runCurrent()
        assertEquals(second, picker.selected)
        assertEquals(listOf("Locked"), picker.needsAuth)
        assertEquals(listOf(first, second), picker.rows)
        current = false
        assertNull(picker.choice)
        picker.stop()
        picker.stop()
        runCurrent()
        assertEquals(2, closes)
    }

    @Test fun catalogUsesChoiceAtDeliveryAndClearsRowsWhenStreamEnds() = runTest {
        val signals = Channel<Unit>(Channel.UNLIMITED)
        var observed: ServerDraft? = null
        val picker = ServerPicker(this, { true }) {
            object : AgentUpdates {
                override suspend fun next(selection: () -> ServerDraft): AgentUpdate? {
                    if (signals.receiveCatching().isClosed) return null
                    val draft = selection()
                    observed = draft
                    return if (draft.choice == null) update(first) else AgentUpdate(listOf(first, second), draft)
                }
                override fun close() {}
            }
        }
        picker.start()
        signals.trySend(Unit)
        runCurrent()
        picker.choose(second, null, null)
        picker.setMode("plan")
        signals.trySend(Unit)
        runCurrent()
        assertEquals("q", observed?.choice?.provider)
        assertEquals("plan", observed?.choice?.mode)
        signals.close()
        runCurrent()
        assertNull(picker.choice)
        assertTrue(picker.rows.isEmpty())
    }
}
