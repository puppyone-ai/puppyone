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
import uniffi.po_mobile.ComputerKind
import uniffi.po_mobile.MachineTarget
import uniffi.po_mobile.MobileAgentsInterface

class CloudAgentsTest {
    private val first = MachineTarget("pc", ComputerKind.CLOUD, "first")
    private val pc = Computer("pc", "Cloud", "lisa", "#112233", "cloud", Status.RUNNING,
        null, null, null, null, emptyList(), target = first)

    private class Listener : MobileAgentsInterface, AutoCloseable {
        var reads = 0
        var actions = 0
        var left = 0
        var closed = 0
        override fun leave() { left++ }
        override fun close() { closed++ }
        override fun probeStatus(target: MachineTarget): Boolean {
            actions++
            return true
        }
        override fun retry(target: MachineTarget, cliId: String): Boolean {
            actions++
            return true
        }
        override fun selectAgent(target: MachineTarget, cliId: String?, model: String?, effort: String?): Boolean {
            actions++
            return true
        }
        override fun computerInfo(target: MachineTarget, computerName: String): ComputerAgentsInfo {
            reads++
            return ComputerAgentsInfo(target, null, false, false, true, null, emptyList(), null)
        }
    }

    @Test fun delayedEventsFromThePreviousLoginDoNotReadTheNewAccount() {
        val agents = CloudAgents { if (it == pc.id) pc else null }
        val old = Listener()
        val next = Listener()
        lateinit var delayed: (String) -> Unit
        agents.connect { refresh -> delayed = refresh; old }
        assertTrue(agents.connected)
        delayed("removed")
        assertEquals(0, old.reads)
        delayed(pc.id)
        assertEquals(pc.id, agents.info(pc.id)?.target?.id)
        agents.connect { next }
        assertEquals(1, old.left)
        assertEquals(1, old.closed)
        delayed(pc.id)
        assertNull(agents.info(pc.id))
        assertEquals(0, next.reads)
        agents.probe(first)
        agents.info(pc.id)
        agents.info(pc.id)
        assertEquals(1, next.reads)
        agents.clear()
        agents.clear()
        assertFalse(agents.connected)
        assertEquals(1, next.closed)
        assertNull(agents.info(pc.id))
    }

    @Test fun replacingAComputerCannotTransferItsMenuOrCommands() {
        var current = pc
        val agents = CloudAgents { current }
        val service = Listener()
        agents.connect { service }
        agents.refresh(pc.id)
        val menu = requireNotNull(agents.info(pc.id))
        val replacement = first.copy(admission = "next")
        current = pc.copy(target = replacement)
        assertNull(agents.info(pc.id))
        assertFalse(agents.select(menu.target, null))
        assertFalse(agents.retry(menu.target, "codex"))
        assertFalse(agents.probe(menu.target))
        assertEquals(0, service.actions)
        assertTrue(agents.select(replacement, null))
        assertEquals(1, service.actions)
        assertEquals(replacement, agents.info(pc.id)?.target)
    }

    @Test fun aPersonalComputerCannotBeTreatedAsACloudCli() {
        val service = Listener()
        val agents = CloudAgents { pc.copy(kind = "device", target = first.copy(kind = ComputerKind.DEVICE)) }
        agents.connect { service }
        agents.refresh(pc.id)
        agents.select(first, "codex")
        agents.probe(first)
        agents.retry(first, "codex")
        assertEquals(0, service.reads)
        assertEquals(0, service.actions)
    }
}
