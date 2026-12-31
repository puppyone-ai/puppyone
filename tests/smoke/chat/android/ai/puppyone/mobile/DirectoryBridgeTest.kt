package ai.puppyone.mobile

import ai.puppyone.mobile.model.Computer
import ai.puppyone.mobile.model.FileNode
import ai.puppyone.mobile.model.ShapeCatalog
import ai.puppyone.mobile.model.Status
import org.junit.Assert.*
import org.junit.Test
import uniffi.po_mobile.AccountInfo
import uniffi.po_mobile.AccountState
import uniffi.po_mobile.AgentsEvents
import uniffi.po_mobile.ComputerKind
import uniffi.po_mobile.DirectoryStatus
import uniffi.po_mobile.ListedSession
import uniffi.po_mobile.MachineTarget
import uniffi.po_mobile.SessionAnchor
import uniffi.po_mobile.SpaceInfo
import uniffi.po_mobile.accountTransition
import uniffi.po_mobile.creationOptions
import uniffi.po_mobile.debugDemoAgents
import uniffi.po_mobile.fileDisplayKind
import uniffi.po_mobile.prepareCloudCreation
import uniffi.po_mobile.reconcileChatDirectory

/** Runs against the packaged Rust library on the device. No network or account required. */
class DirectoryBridgeTest {
    @Test fun debugAgentMenuDeniesStaleTargetsAndClosedSubscriptions() {
        val target = MachineTarget("demo", ComputerKind.CLOUD, "demo")
        val stale = target.copy(admission = "old")
        val events = object : AgentsEvents {
            override fun changed(computerId: String) = Unit
        }
        debugDemoAgents("menu", target.id, events).use { service ->
            assertEquals("codex", service.computerInfo(target, "Studio")?.selectedCli)
            assertFalse(service.selectAgent(stale, null, null, null))
            assertNull(service.computerInfo(stale, "Studio"))
            assertFalse(service.selectAgent(target, "unknown", null, null))
            assertEquals("codex", service.computerInfo(target, "Studio")?.selectedCli)
            assertTrue(service.selectAgent(target, null, null, null))
            assertNull(service.computerInfo(target, "Studio")?.selectedCli)
            service.leave()
            assertFalse(service.probeStatus(target))
            assertNull(service.computerInfo(target, "Studio"))
        }
    }

    @Test fun creationUsesStableMembershipAndStopsAfterRevocation() {
        val a = SpaceInfo("a", "Design", true, true)
        val b = SpaceInfo("b", "Design", false, true)
        assertNull(creationOptions(listOf(a, b), null).selected)
        assertEquals(b, creationOptions(listOf(a, b), "b").selected)
        assertNull(creationOptions(listOf(a), "b").selected)
        assertNull(creationOptions(listOf(a, b.copy(canCreateProjects = false)), "b").selected)
        assertEquals(a, creationOptions(listOf(a), null).selected)
    }

    @Test fun aLoginSurvivesOfflineAndSuspendsButDoesNotSurviveReplacement() {
        fun snapshot(state: AccountState, login: String?) =
            AccountInfo(state, login, "same@example.org", null)
        val first = accountTransition(null, snapshot(AccountState.SIGNED_IN, "first"))
        assertTrue(first.signedIn)
        assertFalse(first.reset)
        val offline = accountTransition(first.login, snapshot(AccountState.OFFLINE, "first"))
        assertTrue(offline.signedIn)
        assertFalse(offline.reset)
        val restoring = accountTransition(offline.login, snapshot(AccountState.RESTORING, null))
        assertFalse(restoring.signedIn)
        assertFalse(restoring.reset)
        assertTrue(accountTransition(restoring.login, snapshot(AccountState.BLOCKED, null)).reset)
        val second = accountTransition(restoring.login, snapshot(AccountState.SIGNED_IN, "second"))
        assertTrue(second.reset)
        assertTrue(second.signedIn)
        assertFalse(accountTransition(second.login, snapshot(AccountState.SIGNED_IN, "second")).reset)
    }

    @Test fun sampleTilesAndChatFilesUseTheDirectoryFormatRegistry() {
        val node = FileNode("Report.Final.MD", "Today", "12 KB", null)
        assertEquals("markdown", node.kind)
        assertEquals(node.kind, fileDisplayKind("docs/Report.Final.MD"))
        assertEquals("folder", node.copy(kids = emptyList()).kind)
    }

    @Test fun markGeometryAndDefaultSuggestionsComeFromTheClient() {
        val marks = ShapeCatalog.live()
        val first = marks.suggestions(emptyList())
        assertEquals(marks.pickerOrder, first.shapes)
        val shape = first.shapes.first()
        val label = marks.shapes.getValue(shape).nick
        assertEquals(label, first.names[shape])
        val used = Computer("a", label.uppercase(), shape, first.color.lowercase(), "cloud", Status.RUNNING,
            null, null, null, null, emptyList())
        val next = marks.suggestions(listOf(used))
        assertFalse(shape in next.shapes)
        assertEquals("$label 2", next.names[shape])
        assertNotEquals(first.color, next.color)
    }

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
