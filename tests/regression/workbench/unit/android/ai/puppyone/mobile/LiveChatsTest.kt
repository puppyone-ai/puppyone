package ai.puppyone.mobile

import ai.puppyone.mobile.model.Agent
import ai.puppyone.mobile.model.Chat
import ai.puppyone.mobile.model.ChatConnector
import ai.puppyone.mobile.model.ChatState
import ai.puppyone.mobile.model.CloudAgents
import ai.puppyone.mobile.model.Computer
import ai.puppyone.mobile.model.Decision
import ai.puppyone.mobile.model.LiveChats
import ai.puppyone.mobile.model.Status
import ai.puppyone.mobile.model.WorkspaceDirectory
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.*
import org.junit.Test
import uniffi.po_mobile.ApprovalDecision
import uniffi.po_mobile.ChatInfo
import uniffi.po_mobile.ChatProgress
import uniffi.po_mobile.ChatUpdate
import uniffi.po_mobile.ComputerKind
import uniffi.po_mobile.LiveChatInterface
import uniffi.po_mobile.MachineTarget

@OptIn(ExperimentalCoroutinesApi::class)
class LiveChatsTest {
    private class Handle(val changed: () -> Unit) : LiveChatInterface, AutoCloseable {
        var progress = ChatProgress.IDLE
        var title = "Remote"
        var refused = false
        var writes = 0
        var leaves = 0
        var closes = 0
        val revisions = mutableListOf<ULong>()

        override fun info() = ChatInfo("s", title, emptyList(), null, progress, null, null,
            false, false, false, false, null, null, false)
        override fun readUpdate(after: ULong): ChatUpdate {
            revisions += after
            return ChatUpdate(after + 1uL, true, emptyList(), info())
        }
        override fun approve(action: String, decision: ApprovalDecision) { writes++ }
        override fun stop() { writes++ }
        override fun choose(cliId: String?, model: String?, effort: String?): Boolean { writes++; return true }
        override fun retryRefused(requestId: String) { writes++ }
        override fun send(text: String) { writes++; check(!refused) { "Not accepted" } }
        override fun sendWorkspaceFiles(text: String, paths: List<String>) = error("unexpected attachment")
        override fun refreshHistory() = true
        override fun dismissError() {}
        override fun leave() { leaves++ }
        override fun close() { closes++ }
    }

    private class Fixture(scope: TestScope) {
        val host = Computer("pc", "Cloud", "lisa", "#123456", "cloud", Status.RUNNING,
            null, null, null, null, emptyList(), target = MachineTarget("pc", ComputerKind.CLOUD, "first"))
        val row = Chat("row", host.id, null, "puppy", null, "Original", "", ChatState.DONE,
            emptyList(), sessionId = "s", admission = "first")
        val directory = WorkspaceDirectory(listOf(host), listOf(row))
        val handles = mutableListOf<Handle>()
        var signedIn = true
        var finished = 0
        var refused = false
        val service = LiveChats(scope, directory, ChatConnector { _, _, refresh ->
            Handle(refresh).also { it.refused = refused; handles += it }
        }, CloudAgents(directory::computer), { signedIn }, {}, { finished++ }, StandardTestDispatcher(scope.testScheduler))
    }

    @Test fun eachVisitReadsOneInitialSnapshotAndRejectsOldCallbacks() = runTest {
        val f = Fixture(this)
        f.service.open("row")
        f.service.open("row")
        val first = f.handles.single()
        repeat(10) { first.changed() }
        runCurrent()
        assertEquals(listOf(0uL), first.revisions)
        f.service.close("row")
        f.service.open("row")
        runCurrent()
        val current = f.handles.last()
        first.changed()
        advanceTimeBy(100)
        runCurrent()
        assertEquals(listOf(0uL), current.revisions)
        repeat(8) { current.changed() }
        runCurrent()
        assertEquals(listOf(0uL, 1uL), current.revisions)
        f.service.clear()
        f.service.clear()
        runCurrent()
        assertEquals(listOf(1, 1), f.handles.map { it.leaves })
        assertEquals(listOf(1, 1), f.handles.map { it.closes })
    }

    @Test fun leavingAWorkingChatRetiresItAfterExactlyOneCompletion() = runTest {
        val f = Fixture(this)
        f.service.open("row")
        val live = f.handles.single()
        live.progress = ChatProgress.WORKING
        runCurrent()
        f.service.close("row")
        assertTrue("row" in f.service.openIds)
        live.progress = ChatProgress.IDLE
        live.changed()
        advanceTimeBy(100)
        runCurrent()
        assertTrue(f.service.openIds.isEmpty())
        assertEquals(1, f.finished)
        assertEquals(1, live.closes)
    }

    @Test fun replacedComputerAndSignOutRejectWritesEvenWithALiveReader() = runTest {
        val f = Fixture(this)
        f.service.open("row")
        val live = f.handles.single()
        runCurrent()
        f.directory.computers[0] = f.host.copy(target = f.host.target!!.copy(admission = "second"))
        fun attempt() {
            assertFalse(f.service.send("row", "new", emptyList()))
            f.service.retryRefused("row", "request")
            f.service.stop("row")
            f.service.decide("row", Decision.ONCE, "old")
            f.service.setAgent("row", Agent.CODEX, null, null)
        }
        attempt()
        f.signedIn = false
        f.directory.computers[0] = f.host
        attempt()
        live.title = "late"
        live.changed()
        advanceTimeBy(100)
        assertEquals("Remote", f.directory.chat("row")?.t)
        assertEquals(0, live.writes)
        f.service.clear()
    }

    @Test fun unsuccessfulFirstSendLeavesNoPhantomRowOrReader() = runTest {
        val f = Fixture(this)
        f.refused = true
        val id = f.directory.newChat(f.host, null, Agent.PUPPY, null, "prompt", commands = f.service)
        runCurrent()
        assertNull(id)
        assertEquals(listOf(f.row), f.directory.chats.toList())
        assertTrue(f.service.openIds.isEmpty())
        assertEquals(1, f.handles.single().closes)
    }
}
