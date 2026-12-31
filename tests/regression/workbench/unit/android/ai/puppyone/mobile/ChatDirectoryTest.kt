package ai.puppyone.mobile

import ai.puppyone.mobile.model.Chat
import ai.puppyone.mobile.model.ChatPage
import ai.puppyone.mobile.model.ChatSnapshot
import ai.puppyone.mobile.model.ChatState
import ai.puppyone.mobile.model.Computer
import ai.puppyone.mobile.model.HistoryUpdates
import ai.puppyone.mobile.model.ServerHistory
import ai.puppyone.mobile.model.historyLocations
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
import uniffi.po_mobile.PersonalHistoryChange
import uniffi.po_mobile.PersonalHistoryUpdate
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

    private class Feed(val read: suspend () -> PersonalHistoryUpdate?) : HistoryUpdates {
        var closes = 0
        override suspend fun next() = read()
        override fun close() { closes++ }
    }

    private fun change(state: PersonalHistoryChange, folder: String = "a", admission: String = "grant", issue: String? = null) =
        PersonalHistoryUpdate(folder, admission, state, false, issue)

    @Test fun lateSuccessAndDenialAreFencedByTheRequestAndGrant() = runBlocking {
        val reader = ServerHistory()
        val places = computer.historyLocations
        val pages = mutableListOf<PersonalHistoryPage?>()
        val delayed = CompletableDeferred<Unit>()
        val old = Feed {
            delayed.await()
            change(PersonalHistoryChange.Denied, issue = "Old denial")
        }
        val first = launch(start = CoroutineStart.UNDISPATCHED) {
            reader.follow(computer.id, places, { true }, { old }) { _, page -> pages.add(page) }
        }
        val latest = listOf(
            change(PersonalHistoryChange.Available(history)),
            change(PersonalHistoryChange.Unavailable, issue = "Offline"),
            change(PersonalHistoryChange.Denied, "b", "other", "Denied"),
        ).iterator()
        val active = Feed { if (latest.hasNext()) latest.next() else null }
        reader.follow(computer.id, places, { true }, { active }) { _, page -> pages.add(page) }
        delayed.complete(Unit)
        first.join()
        assertEquals(listOf(history, null), pages)
        assertEquals("Denied", reader.failure)
        assertFalse(reader.loading)
        assertEquals(1, old.closes)
        assertEquals(1, active.closes)
    }

    @Test fun loginChangeAndReissuedAdmissionsRejectBufferedUpdates() = runBlocking {
        val reader = ServerHistory()
        val places = computer.historyLocations
        val old = Feed { change(PersonalHistoryChange.Denied, "b", "revoked") }
        reader.follow(computer.id, places, { true }, { old }) { _, _ -> fail("Reissued grant") }
        var current = true
        val late = Feed {
            current = false
            change(PersonalHistoryChange.Available(history))
        }
        reader.follow(computer.id, places, { current }, { late }) { _, _ -> fail("Signed out") }
        assertEquals(1, old.closes)
        assertEquals(1, late.closes)
        assertTrue(computer.copy(paused = true).historyLocations.isEmpty())
        assertTrue(computer.copy(status = Status.OFFLINE).historyLocations.isEmpty())
    }

    @Test fun leavingOrCancellingStopsTheRightSourceOnce() = runBlocking {
        val reader = ServerHistory()
        val wait = CompletableDeferred<Unit>()
        val pending = Feed {
            wait.await()
            change(PersonalHistoryChange.Available(history))
        }
        val request = launch(start = CoroutineStart.UNDISPATCHED) {
            reader.follow(computer.id, computer.historyLocations, { true }, { pending }) { _, _ -> fail("Left history") }
        }
        reader.stop("not this computer")
        assertEquals(0, pending.closes)
        reader.stop(computer.id)
        wait.complete(Unit)
        request.join()
        assertEquals(1, pending.closes)
        val cancelled = Feed { kotlinx.coroutines.awaitCancellation() }
        val job = launch(start = CoroutineStart.UNDISPATCHED) {
            reader.follow(computer.id, computer.historyLocations, { true }, { cancelled }) { _, _ -> fail("Cancelled") }
        }
        job.cancel()
        job.join()
        assertEquals(1, cancelled.closes)
        assertFalse(reader.loading)
    }
}
