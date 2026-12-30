package ai.puppyone.mobile

import ai.puppyone.mobile.model.Chat
import ai.puppyone.mobile.model.ChatPage
import ai.puppyone.mobile.model.ChatSnapshot
import ai.puppyone.mobile.model.ChatState
import ai.puppyone.mobile.model.Computer
import ai.puppyone.mobile.model.HistoryReads
import ai.puppyone.mobile.model.Status
import ai.puppyone.mobile.model.Turn
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test
import uniffi.po_mobile.ComputerKind
import uniffi.po_mobile.DirectoryStatus
import uniffi.po_mobile.MachineTarget
import uniffi.po_mobile.MobileException
import uniffi.po_mobile.PersonalChatProject
import uniffi.po_mobile.PersonalHistoryPage
import uniffi.po_mobile.SessionInfo
import uniffi.po_mobile.SessionPlacement

class ChatDirectoryTest {
    private val computer = Computer("opaque", "Host", "macbook", "#111111", "device", Status.ONLINE,
        null, null, null, null, listOf("a", "b"), registration = "reg",
        target = MachineTarget("opaque", ComputerKind.DEVICE, "peer"),
        agentAdmissions = mapOf("a" to "grant", "b" to "other"))
    private val row = SessionInfo("new-remote", computer.id, "Title", "cloud_pi", "Sam", "2026-12-11T01:00:00Z", true)
    private val history = PersonalHistoryPage(listOf(PersonalChatProject("home", "Home", listOf(row.id))),
        listOf(row.copy(id = "archived")), listOf(row), false)

    @Test fun onlyTheExplicitSessionIdentifiesAnExistingChat() {
        val draft = Chat("opaque", computer.id, "a", "codex", null, "Title", "Now", ChatState.DRAFT,
            emptyList(), admission = "grant")
        val reply = ChatSnapshot(emptyList(), ChatState.DONE, "opaque", "Saved", null, false, false, null)
        val saved = reply.applyTo(draft)
        assertEquals("opaque", saved.sessionId)
        assertSame(saved, reply.copy(session = "elsewhere", title = "Wrong").applyTo(saved))
        assertSame(draft, reply.copy(session = "").applyTo(draft))
    }

    @Test fun openTranscriptAndPersonalProviderSurviveWhileSummaryAndGroupingChange() {
        val page = ChatPage.personal("a", history)
        val live = Chat("local", computer.id, "a", "cloud_pi", null, "Live", "Now", ChatState.APPROVAL,
            listOf(Turn("Hello")), sessionId = row.id, approvalId = "ask", admission = "grant")
        val result = page.project("grant", listOf(live),
            listOf(SessionPlacement("local", 0u, true), SessionPlacement("other", 1u, false)))
        assertEquals(DirectoryStatus.PARTIAL, page.status)
        assertEquals("Live", result.first().t)
        assertEquals("ask", result.first().approvalId)
        assertEquals(live.turns, result.first().turns)
        assertEquals("home", result.first().serverProject?.id)
        assertFalse(result.first().historyOnly)
        assertTrue(result.last().historyOnly)
        assertEquals("cloud_pi", result.last().a)
        assertEquals("archived", result.last().sessionId)
        assertEquals("other", result.last().id)
        assertEquals("grant", result.last().admission)
        assertEquals("a", result.last().f)
        assertFalse(page.contains(computer, live.copy(f = "b")))
        val closed = page.project("grant", listOf(live), listOf(SessionPlacement("local", 0u, false))).single()
        assertTrue(closed.directoryOnly)
        assertNull(closed.approvalId)
        assertEquals(DirectoryStatus.DENIED, ChatPage.personal("a", null).status)
    }

    @Test fun lateSuccessAndDenialAreFencedByTheRequestAndGrant() = runBlocking {
        var current = computer
        val reads = HistoryReads()
        val pages = mutableListOf<PersonalHistoryPage?>()
        val delayed = CompletableDeferred<Unit>()
        val first = launch(start = CoroutineStart.UNDISPATCHED) {
            reads.load(computer, "a", { current }, {
                delayed.await()
                throw MobileException.DirectoryDenied("old grant")
            }) { pages.add(it) }
        }
        reads.load(computer, "a", { current }, { history }) { pages.add(it) }
        delayed.complete(Unit)
        first.join()
        assertEquals(listOf(history), pages)
        reads.load(computer, "b", { current }, {
            assertEquals("other", it)
            current = current.copy(agentAdmissions = mapOf("a" to "grant", "b" to "new"))
            history
        }) { fail("replaced grant") }
        reads.load(computer, "a", { current }, {
            reads.clear()
            history
        }) { fail("signed out") }
        try {
            reads.load(computer, "a", { current }, { throw MobileException.DirectoryDenied("denied") }) { pages.add(it) }
            fail("Expected the current refusal")
        } catch (_: MobileException.DirectoryDenied) {
            assertEquals(listOf(history, null), pages)
        }
    }
}
