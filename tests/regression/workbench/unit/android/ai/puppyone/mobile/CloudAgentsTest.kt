package ai.puppyone.mobile

import ai.puppyone.mobile.model.CloudAgents
import ai.puppyone.mobile.model.Computer
import ai.puppyone.mobile.model.Status
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.po_mobile.ComputerAgentsInfo
import uniffi.po_mobile.MobileAgentsInterface

class CloudAgentsTest {
    private val pc = Computer("pc", "Cloud", "lisa", "#112233", "cloud", Status.RUNNING,
        null, null, null, null, emptyList())

    private class Listener : MobileAgentsInterface, AutoCloseable {
        var reads = 0
        var actions = 0
        var left = 0
        var closed = 0
        override fun leave() { left++ }
        override fun close() { closed++ }
        override fun probeStatus(computerId: String) { actions++ }
        override fun cancelSignIn(computerId: String) { actions++ }
        override fun reopenSignIn(computerId: String) { actions++ }
        override fun requestSignIn(computerId: String, cliId: String) { actions++ }
        override fun retry(computerId: String, cliId: String) { actions++ }
        override fun selectAgent(computerId: String, cliId: String?, model: String?, effort: String?) { actions++ }
        override fun computerInfo(computerId: String, computerName: String): ComputerAgentsInfo {
            reads++
            return ComputerAgentsInfo(computerId, null, false, false, true, null, emptyList(), null)
        }
    }

    @Test fun delayedEventsFromThePreviousLoginDoNotReadTheNewAccount() {
        val agents = CloudAgents { if (it == pc.id) pc else null }
        val old = Listener()
        val next = Listener()
        lateinit var accepted: (String?) -> Boolean
        lateinit var delayed: (String) -> Unit
        agents.connect { active, refresh -> accepted = active; delayed = refresh; old }
        assertTrue(accepted(pc.id))
        assertFalse(accepted("removed"))
        delayed(pc.id)
        assertEquals(pc.id, agents.info(pc.id)?.computerId)
        agents.connect { _, _ -> next }
        assertEquals(1, old.left)
        assertEquals(1, old.closed)
        assertFalse(accepted(null))
        delayed(pc.id)
        assertNull(agents.info(pc.id))
        assertEquals(0, next.reads)
        agents.probe(pc.id)
        agents.info(pc.id)
        agents.info(pc.id)
        assertEquals(1, next.reads)
        agents.clear()
        agents.clear()
        assertFalse(agents.connected)
        assertEquals(1, next.closed)
        assertNull(agents.info(pc.id))
    }

    @Test fun aPersonalComputerCannotBeTreatedAsACloudCli() {
        val service = Listener()
        val agents = CloudAgents { pc.copy(kind = "device") }
        agents.connect { _, _ -> service }
        agents.refresh(pc.id)
        agents.select(pc.id, "codex")
        agents.probe(pc.id)
        agents.requestSignIn(pc.id, "codex")
        agents.reopenSignIn(pc.id)
        agents.cancelSignIn(pc.id)
        agents.retry(pc.id, "codex")
        assertEquals(0, service.reads)
        assertEquals(0, service.actions)
    }
}
