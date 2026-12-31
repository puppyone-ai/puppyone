package ai.puppyone.mobile

import ai.puppyone.mobile.model.Agent
import ai.puppyone.mobile.model.Backend
import ai.puppyone.mobile.model.ChatState
import ai.puppyone.mobile.model.Decision
import ai.puppyone.mobile.model.Route
import ai.puppyone.mobile.model.Status
import ai.puppyone.mobile.model.Store
import android.content.Context
import android.content.pm.PackageManager
import android.content.res.AssetManager
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.mockito.ArgumentMatchers.anyString
import org.mockito.Mockito.`when`
import org.mockito.Mockito.mock
import java.io.FileInputStream

@OptIn(ExperimentalCoroutinesApi::class)
class StoreTest {
    private lateinit var dispatcher: TestDispatcher

    @Before
    fun setUp() {
        dispatcher = StandardTestDispatcher()
        Dispatchers.setMain(dispatcher)
    }

    @After
    fun tearDown() {
        Dispatchers.resetMain()
    }

    private fun newSampleStore(): Store {
        val assetFile = ModelsTest.resolveSampleDataFile()
        val assets = mock(AssetManager::class.java)
        `when`(assets.open("sample-data.json")).thenAnswer { FileInputStream(assetFile) }
        val ctx = mock(Context::class.java)
        `when`(ctx.applicationContext).thenReturn(ctx)
        `when`(ctx.assets).thenReturn(assets)
        `when`(ctx.checkSelfPermission(anyString())).thenReturn(PackageManager.PERMISSION_DENIED)
        return Store.sample(ctx)
    }

    @Test
    fun deniedNotificationPermissionOrSampleBackendNeverEnablesDelivery() {
        val ctx = mock(Context::class.java)
        `when`(ctx.checkSelfPermission(anyString())).thenReturn(PackageManager.PERMISSION_DENIED)
        assertFalse(Notifications.allowed(ctx))
        val store = newSampleStore()
        store.syncPush("fixture".repeat(10))
        assertFalse(store.pushReady)
    }

    @Test
    fun missingCoreCannotAdvertiseSampleCapabilities() {
        val caps = Backend.CoreBackend(null).capabilities
        assertFalse(caps.provisioning)
        assertFalse(caps.computerAdmin)
        assertFalse(caps.terminal)
        assertFalse(caps.liveScreen)
        assertFalse(caps.previewScreen)
        assertFalse(caps.attachments)
        assertFalse(caps.localContent)
        assertFalse(caps.remoteContent)
        assertFalse(caps.push)
        assertFalse(caps.ownComputerSetup)
        assertTrue(caps.localAgents.isEmpty())
        assertFalse(caps.chatEditing)
        assertFalse(caps.sizeAndRegion)
        assertTrue(Backend.Sample.capabilities.provisioning)
    }

    @Test
    fun sampleStoreInitializesLookupsNavigationAndScreenChat() {
        val store = newSampleStore()
        assertTrue(store.capabilities.localContent)
        assertFalse(store.capabilities.remoteContent)
        assertTrue(store.signedIn)
        assertTrue(store.askForNotifications)
        assertNotNull(store.computer("todo"))
        assertNotNull(store.chat("c1"))
        assertTrue(store.chatsOn("todo").any { it.id == "c1" })
        assertTrue(store.isBusy("todo"))
        assertFalse(store.isBusy("bondi"))
        assertTrue(store.rootFolders("todo").isNotEmpty())
        assertNull(store.node("todo", listOf("does-not-exist")))

        // Stack navigation & screenChat only activate for non-creating cloud computers.
        assertNull(store.screenChat)
        store.pop() // safe on empty stack
        store.push(Route.ChatR("c1")) // on cloud computer todo
        assertEquals("c1", store.screenChat?.id)

        store.push(Route.ChatR("c4")) // on local computer mac
        assertNull(store.screenChat)

        store.pop()
        assertEquals(Route.ChatR("c1"), store.stack.last())
    }

    @Test
    fun aStaleAgentDestinationCannotCreateOrNavigateToADraft() {
        val store = newSampleStore()
        val source = requireNotNull(store.computer("todo"))
        val count = store.chats.size
        assertNull(store.newChat(source.copy(registration = "expired"), null, Agent.CODEX, null, ""))
        store.signOut()
        assertNull(store.newChat(source, null, Agent.CODEX, null, ""))
        assertEquals(count, store.chats.size)
        assertTrue(store.stack.isEmpty())
    }

    @Test
    fun screenConsumersShareInputUntilTheComputerIsRetired() {
        val store = newSampleStore()
        val panel = store.screens.input("todo")
        panel.toggle()
        assertTrue(store.screens.input("todo").enabled)
        store.screens.releaseInput()
        assertFalse(panel.enabled)
        panel.toggle()
        store.deleteComputer("todo")
        assertFalse(panel.available)
        panel.toggle()
        assertFalse(panel.enabled)
    }

    @Test
    fun newChatSendAndStopManageStateAcrossRunningOfflineAndAsleepComputers() {
        val store = newSampleStore()

        // Empty newChat creates a DRAFT at top of chat list.
        val draftId = requireNotNull(store.newChat(requireNotNull(store.computer("todo")), null, Agent.CLAUDE, "Opus 5.5", ""))
        assertEquals(draftId, store.chats.first().id)
        assertEquals(ChatState.DRAFT, store.chat(draftId)?.st)
        assertEquals("New chat", store.chat(draftId)?.t)

        // Sending on an offline computer queues the turn without running.
        val offlineChat = requireNotNull(store.newChat(requireNotNull(store.computer("studio")), null, Agent.PUPPY, null, "Queued prompt"))
        assertEquals(ChatState.QUEUED, store.chat(offlineChat)?.st)
        assertTrue(store.chat(offlineChat)?.turns?.last()?.queued == true)
        assertNull(store.chat(offlineChat)?.turns?.last()?.startedAt)

        // Sending on a running computer enters WORKING; stop() ends it with Stopped note.
        val liveChat = requireNotNull(store.newChat(requireNotNull(store.computer("todo")), null, Agent.PUPPY, null, "Run check"))
        assertEquals(ChatState.WORKING, store.chat(liveChat)?.st)
        store.stop(liveChat)
        val stopped = store.chat(liveChat)!!
        assertEquals(ChatState.DONE, stopped.st)
        assertTrue(stopped.turns.last().a.any { it.t == "note" && it.text == "Stopped." })

        // Sending on an asleep cloud computer wakes it and finishes the simulated reply.
        assertEquals(Status.ASLEEP, store.computer("bondi")?.status)
        val asleepChat = requireNotNull(store.newChat(requireNotNull(store.computer("bondi")), null, Agent.PUPPY, null, "Wake up and inspect"))
        assertEquals(Status.WAKING, store.computer("bondi")?.status)
        assertEquals(ChatState.WORKING, store.chat(asleepChat)?.st)

        // Advance virtual clock through wake (6s) + simulated script (4s).
        dispatcher.scheduler.advanceTimeBy(12_000)
        dispatcher.scheduler.runCurrent()

        assertEquals(Status.RUNNING, store.computer("bondi")?.status)
        val finished = store.chat(asleepChat)!!
        assertEquals(ChatState.DONE, finished.st)
        assertTrue(finished.turns.last().a.any { it.text.contains("收到：「Wake up and inspect」") })
    }

    @Test
    fun stoppingWhileThePreviewWakesCancelsItsEntirePendingScript() {
        val store = newSampleStore()
        val id = requireNotNull(store.newChat(requireNotNull(store.computer("bondi")), null,
            Agent.PUPPY, null, "Wake"))
        dispatcher.scheduler.runCurrent()
        store.stop(id)
        val stopped = store.chat(id)
        dispatcher.scheduler.advanceTimeBy(20_000)
        dispatcher.scheduler.runCurrent()
        assertEquals(ChatState.DONE, stopped?.st)
        assertEquals(stopped, store.chat(id))
    }

    @Test
    fun decideHandlesDenyAlwaysAndOnceApprovals() {
        // Deny branch clears ask and completes immediately.
        val denyStore = newSampleStore()
        assertEquals(ChatState.APPROVAL, denyStore.chat("c3")?.st)
        denyStore.decide("c3", Decision.DENY)
        val denied = denyStore.chat("c3")!!
        assertEquals(ChatState.DONE, denied.st)
        assertNull(denied.turns.last().ask)
        assertFalse(denied.alwaysAllow)
        assertTrue(denied.turns.last().a.any { it.text.contains("好，没推") })

        // Always branch sets alwaysAllow and runs completion script.
        val allowStore = newSampleStore()
        allowStore.decide("c3", Decision.ALWAYS)
        assertEquals(ChatState.WORKING, allowStore.chat("c3")?.st)
        assertTrue(allowStore.chat("c3")?.alwaysAllow == true)
        assertNull(allowStore.chat("c3")?.turns?.last()?.ask)

        dispatcher.scheduler.advanceTimeBy(5_000)
        dispatcher.scheduler.runCurrent()
        val allowed = allowStore.chat("c3")!!
        assertEquals(ChatState.DONE, allowed.st)
        assertTrue(allowed.turns.last().a.any { it.text.contains("推上去了") })

        // Calling decide on a non-approval chat does nothing.
        val turnsBefore = allowStore.chat("c1")?.turns
        allowStore.decide("c1", Decision.ONCE)
        assertEquals(ChatState.DONE, allowStore.chat("c1")?.st)
        assertEquals(turnsBefore, allowStore.chat("c1")?.turns)
    }

    @Test
    fun chatEditsAndAgentSelectionUpdateStoreCleanly() {
        val store = newSampleStore()
        store.renameChat("c1", "   ")
        assertEquals("Git 文件清单验收", store.chat("c1")?.t)

        store.renameChat("c1", "Renamed chat")
        assertEquals("Renamed chat", store.chat("c1")?.t)

        store.setAgent("c1", Agent.CODEX, "gpt-5.4", "high")
        val updated = store.chat("c1")!!
        assertEquals("codex", updated.a)
        assertEquals("gpt-5.4", updated.model)
        assertEquals("high", updated.effort)

        store.push(Route.ChatR("c1"))
        store.push(Route.Settings)
        store.deleteChat("c1")
        assertNull(store.chat("c1"))
        assertFalse(store.stack.contains(Route.ChatR("c1")))
        assertTrue(store.stack.contains(Route.Settings))
    }

    @Test
    fun computerLifecycleCreateRestartDeleteAndRestoreWorkDeterministically() {
        val store = newSampleStore()

        // sleep() only affects cloud computers.
        store.sleep("mac")
        assertEquals(Status.ONLINE, store.computer("mac")?.status)
        store.sleep("todo")
        assertEquals(Status.ASLEEP, store.computer("todo")?.status)

        // wake() moves ASLEEP -> WAKING -> RUNNING after 6s virtual time.
        store.wake("todo")
        assertEquals(Status.WAKING, store.computer("todo")?.status)
        dispatcher.scheduler.advanceTimeBy(6_500)
        dispatcher.scheduler.runCurrent()
        assertEquals(Status.RUNNING, store.computer("todo")?.status)

        // restart() stops working chats on that computer and returns to RUNNING after 4s.
        store.restart("todo")
        assertEquals(Status.RESTARTING, store.computer("todo")?.status)
        assertEquals(ChatState.DONE, store.chat("c2")?.st)
        dispatcher.scheduler.advanceTimeBy(4_500)
        dispatcher.scheduler.runCurrent()
        assertEquals(Status.RUNNING, store.computer("todo")?.status)

        // rename / look / sleepAfter
        store.renameComputer("todo", "   ")
        assertEquals("To-Do-List", store.computer("todo")?.name)
        store.renameComputer("todo", "Fitness Box")
        store.setLook("todo", "nextcube", "#1BAF7A")
        store.setSleepAfter("todo", "4 hours")
        val edited = store.computer("todo")!!
        assertEquals("Fitness Box", edited.name)
        assertEquals("nextcube", edited.shape)
        assertEquals("#1BAF7A", edited.color)
        assertEquals("4 hours", edited.sleepAfter)

        // createComputer progresses from CREATING -> RUNNING and screenChat hides while CREATING.
        val createdId = store.createComputer("New Lab", "imacg3", "#5D7D9C", "Small", "Tokyo")
        assertEquals(Status.CREATING, store.computer(createdId)?.status)
        assertEquals(0f, store.createProgress[createdId]!!, 0.001f)
        val createdChat = requireNotNull(store.newChat(requireNotNull(store.computer(createdId)), null, Agent.PUPPY, null, ""))
        store.push(Route.ChatR(createdChat))
        assertNull(store.screenChat)

        dispatcher.scheduler.advanceTimeBy(7_000)
        dispatcher.scheduler.runCurrent()
        assertEquals(Status.RUNNING, store.computer(createdId)?.status)
        assertNull(store.createProgress[createdId])
        assertEquals(createdChat, store.screenChat?.id)

        // restore() prepends an undo commit with swapped add/del counts.
        val firstCommit = store.commits["todo"]?.first()
        assertNotNull(firstCommit)
        val beforeCount = store.commits["todo"]!!.size
        store.restore("todo", firstCommit!!.id)
        val commitsAfter = store.commits["todo"]!!
        assertEquals(beforeCount + 1, commitsAfter.size)
        assertTrue(commitsAfter.first().msg.startsWith("Restore"))
        assertEquals(firstCommit.files.first().del, commitsAfter.first().files.first().add)

        // deleteComputer purges the computer, its chats, and all its routes from stack.
        store.stack.clear()
        store.push(Route.ComputerR("todo"))
        store.push(Route.FolderR("todo", listOf("健身")))
        store.push(Route.Settings)
        store.deleteComputer("todo")
        assertNull(store.computer("todo"))
        assertTrue(store.chatsOn("todo").isEmpty())
        assertEquals(listOf(Route.Settings), store.stack.toList())
    }

    @Test
    fun terminalAndSampleAccountTransitionsBehaveDeterministically() {
        val store = newSampleStore()
        store.runTerminal("todo", null, "pwd")
        store.runTerminal("todo", "健身", "pwd")
        store.runTerminal("todo", null, "echo hello world")
        store.runTerminal("todo", null, "whoami")
        store.runTerminal("todo", null, "git status")
        store.runTerminal("todo", null, "bogus-cmd")
        val log = store.terminal["todo"]!!
        assertTrue(log.contains("/home"))
        assertTrue(log.contains("/健身"))
        assertTrue(log.contains("hello world"))
        assertTrue(log.contains("On branch main"))
        assertTrue(log.contains("bogus-cmd: command not found"))

        store.runTerminal("todo", null, "clear")
        assertTrue(store.terminal["todo"]!!.isEmpty())

        // Sample account sign-out / sign-in / cancelSignIn
        store.push(Route.Settings)
        store.signInUrl = "https://puppyone.ai/login"
        store.cancelSignIn()
        assertNull(store.signInUrl)

        store.signOut()
        assertFalse(store.signedIn)
        assertTrue(store.stack.isEmpty())

        store.signIn()
        assertTrue(store.signedIn)
    }
}
