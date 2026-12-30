package ai.puppyone.mobile

import ai.puppyone.mobile.model.Agent
import ai.puppyone.mobile.model.Chat
import ai.puppyone.mobile.model.ChatState
import ai.puppyone.mobile.model.Computer
import ai.puppyone.mobile.model.DiffLine
import ai.puppyone.mobile.model.FileNode
import ai.puppyone.mobile.model.ServerProject
import ai.puppyone.mobile.model.serverGroups
import ai.puppyone.mobile.model.SampleData
import ai.puppyone.mobile.model.Status
import ai.puppyone.mobile.model.Step
import ai.puppyone.mobile.model.StepKind
import ai.puppyone.mobile.model.Turn
import ai.puppyone.mobile.model.agentKey
import ai.puppyone.mobile.model.clock
import ai.puppyone.mobile.model.fmtSeconds
import ai.puppyone.mobile.model.hexColor
import ai.puppyone.mobile.model.of
import ai.puppyone.mobile.model.parseTime
import android.content.Context
import android.content.res.AssetManager
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.mockito.Mockito.`when`
import org.mockito.Mockito.mock
import uniffi.po_mobile.ComputerInfo
import uniffi.po_mobile.MachineTarget
import uniffi.po_mobile.ComputeStatus
import uniffi.po_mobile.ComputerKind
import uniffi.po_mobile.SessionInfo
import uniffi.po_mobile.StepInfo
import uniffi.po_mobile.StepLane
import uniffi.po_mobile.TurnInfo
import java.io.File
import java.io.FileInputStream
import java.util.Locale

class ModelsTest {
    @Test
    fun agentMarksDoNotReplaceProviderIdentity() {
        assertEquals(Agent.PUPPY, Agent.of("puppy"))
        assertEquals(Agent.CLAUDE, Agent.of("claude"))
        assertEquals(Agent.CODEX, Agent.of("codex"))
        assertEquals(Agent.COPILOT, Agent.of("copilot"))
        assertEquals("unknown-agent", Agent.of("unknown-agent").key)
        assertEquals("Antigravity", Agent.of("antigravity").label)
        assertEquals(R.drawable.agent_antigravity, Agent.mark("antigravity", "new-icon").artwork?.launcher)
        assertEquals(R.drawable.agent_antigravity, Agent.mark("custom", "antigravity").artwork?.launcher)
        assertEquals("google-antigravity", Agent.of("google-antigravity").key)
        assertEquals(Agent.CODEX.artwork, Agent.of(" CLOUD-BYO-CODEX ").artwork)
        assertEquals(R.drawable.agent_codex, Agent.CODEX.artwork?.navigation)
        assertEquals(true, Agent.CODEX.artwork?.template)
        assertEquals(null, Agent.of("unknown-agent").artwork)
        assertEquals("", Agent.of("").key)
        assertEquals("acp-codex-custom", Agent.of("acp-codex-custom").key)
        assertEquals(listOf("Opus 5.5", "Sonnet 5.5", "Haiku 4.5"), Agent.CLAUDE.models)
    }

    @Test
    fun statusParsingAndIsUpFlagsMatchContract() {
        assertEquals(Status.RUNNING, Status.of("running"))
        assertEquals(Status.ONLINE, Status.of("Online"))
        assertEquals(Status.ASLEEP, Status.of("ASLEEP"))
        assertEquals(Status.OFFLINE, Status.of("offline"))
        assertEquals(Status.WAKING, Status.of("waking"))
        assertEquals(Status.RESTARTING, Status.of("restarting"))
        assertEquals(Status.CREATING, Status.of("creating"))

        assertTrue(Status.RUNNING.isUp)
        assertTrue(Status.ONLINE.isUp)
        assertFalse(Status.ASLEEP.isUp)
        assertFalse(Status.OFFLINE.isUp)
        assertFalse(Status.WAKING.isUp)
        assertFalse(Status.RESTARTING.isUp)
        assertFalse(Status.CREATING.isUp)
    }

    @Test
    fun computerCloudFlagAndStatusTextFormatting() {
        val cloud = Computer(
            id = "c1", name = "Studio", shape = "imacg3", color = "#5D7D9C", kind = "cloud",
            status = Status.RUNNING, size = "Small", region = "Tokyo", hw = null, seen = null,
            folders = listOf("workspace"),
        )
        assertTrue(cloud.isCloud)
        assertEquals("Running", cloud.statusText)

        val offlineKnown = cloud.copy(kind = "local", status = Status.OFFLINE, seen = "2h ago")
        assertFalse(offlineKnown.isCloud)
        assertEquals("Offline · last seen 2h ago", offlineKnown.statusText)

        val offlineUnknown = offlineKnown.copy(seen = null)
        assertEquals("Offline · last seen a while ago", offlineUnknown.statusText)
    }

    @Test
    fun fileNodePropertiesHandleFoldersExtensionsAndPluralization() {
        val file = FileNode("Report.Final.MD", "Today", "12 KB", null)
        assertFalse(file.isFolder)
        assertEquals("md", file.ext)
        assertEquals("0 items", file.itemCount)

        val noExt = FileNode("Makefile", "Today", "1 KB", null)
        assertEquals("", noExt.ext)

        val singleFolder = FileNode("docs", "Today", null, listOf(file))
        assertTrue(singleFolder.isFolder)
        assertEquals("1 item", singleFolder.itemCount)

        val multiFolder = FileNode("src", "Today", null, listOf(file, noExt))
        assertEquals("2 items", multiFolder.itemCount)
    }

    @Test
    fun hostGroupsKeepGrantIdentityAndProjectOrderEvenWithDuplicateLabels() {
        val a = Chat("1", "device:mac", "a", "codex", null, "One", "", ChatState.DONE, emptyList(),
            sessionId = "one", serverProject = ServerProject("docs", "Same", 1, 0))
        val b = a.copy(id = "2", sessionId = "two", serverProject = ServerProject("src", "Same", 0, 1))
        val c = b.copy(id = "3", sessionId = "three", serverProject = ServerProject("src", "Same", 0, 0))
        val other = c.copy(id = "4", f = "b")
        val groups = listOf(a, other, b, c).serverGroups()
        assertEquals(listOf(listOf(c, b), listOf(a), listOf(other)), groups)
        assertEquals("b", groups.last().single().f)
    }

    @Test
    fun chatResolvesAgentAndFolderName() {
        val nested = Chat(
            id = "ch1", c = "todo", f = "workspace/mobile/ios", a = "claude", model = null,
            t = "Build", tm = "Now", st = ChatState.DONE, turns = emptyList(),
        )
        assertEquals(Agent.CLAUDE, nested.agent)
        assertEquals("ios", nested.folderName)

        val root = nested.copy(f = null, a = "cloud_pi")
        assertEquals(Agent.PUPPY.label, root.agent.label)
        assertEquals("cloud_pi", root.agent.key)
        assertEquals("Home folder", root.folderName)
    }

    @Test
    fun diffLineGenericCapsLinesAndEmitsOverflowSummary() {
        val large = DiffLine.generic("src/App.kt", add = 8, del = 5)
        assertEquals(DiffLine("@", "@@ -1,5 +1,8 @@"), large.first())
        assertEquals(3, large.count { it.kind == "-" })
        // 5 added lines + 1 overflow line
        assertEquals(6, large.count { it.kind == "+" })
        assertTrue(large.last().text.contains("3 行"))

        val empty = DiffLine.generic("empty.txt", add = 0, del = 0)
        assertEquals(listOf(DiffLine("@", "@@ -1,1 +1,1 @@")), empty)
    }

    @Test
    fun formattingHelpersProduceStableOutput() {
        val prevLocale = Locale.getDefault()
        Locale.setDefault(Locale.US)
        try {
            assertEquals("0 s", fmtSeconds(0.0))
            assertEquals("42 s", fmtSeconds(42.0))
            assertEquals("1.5 s", fmtSeconds(1.5))
            assertEquals("1 min 5 s", fmtSeconds(65.0))
            assertEquals("2 min 0 s", fmtSeconds(120.0))

            assertEquals("0:00", clock(0.0))
            assertEquals("0:09", clock(9.0))
            assertEquals("2:05", clock(125.0))

            assertEquals(0xFF5D7D9CL, hexColor("#5D7D9C"))
            assertEquals(0xFF000000L, hexColor("000000"))
        } finally {
            Locale.setDefault(prevLocale)
        }
    }

    @Test
    fun coreConversionsMapBridgeDtosToAndroidModels() {
        assertEquals("claude", agentKey("claude-code"))
        assertEquals("codex", agentKey("CODEX"))
        assertEquals("copilot", agentKey("github-copilot"))
        assertEquals("puppy", agentKey("cloud_pi"))
        assertEquals("unknown", agentKey("unknown"))
        assertEquals("my-claude-adapter", agentKey("my-claude-adapter"))

        assertNotNull(parseTime("2026-12-11T01:02:03Z"))
        assertNull(parseTime("not-a-timestamp"))

        val comp = Computer.of(
            ComputerInfo(
                target = MachineTarget("p-1", ComputerKind.CLOUD, "project"), name = "Cloud Box",
                compute = ComputeStatus.ASLEEP, computeIssue = null,
                shape = "nextcube", color = "#5D7D9C", spaceId = "sp-1",
                spaceName = "Personal", updatedMs = 1_700_000_000_000L,
                canRename = true, canDelete = true,
            ),
        )
        assertTrue(comp.isCloud)
        assertEquals("Personal", comp.space)
        assertEquals(Status.ASLEEP, comp.status)

        val device = Computer.of(
            ComputerInfo(
                target = MachineTarget("d-1", ComputerKind.DEVICE, "peer"), name = "My Mac",
                compute = ComputeStatus.UNKNOWN, computeIssue = null,
                shape = "macbook", color = "#5F6670", spaceId = null,
                spaceName = null, updatedMs = null, canRename = false, canDelete = false,
            ),
        )
        assertFalse(device.isCloud)
        assertTrue(device.personal)
        assertEquals("project", comp.chatAdmission(null))
        assertNull(device.chatAdmission("not-granted"))
        assertEquals(Status.UNKNOWN, device.status)

        val chat = Chat.of(
            SessionInfo(
                id = "s-1", computerId = "p-1", title = "Triage",
                agentId = "codex", ownerName = "Alice",
                updatedAt = "2026-12-11T01:00:00Z", shared = true,
            ),
        )
        assertEquals("codex", chat.a)
        assertEquals("s-1", chat.sessionId)
        assertFalse(chat.id == chat.sessionId)
        assertTrue(chat.directoryOnly)
        assertEquals("Alice", chat.owner)
        assertTrue(chat.shared)
        assertNotNull(chat.updated)

        val thinkStep = Step.of(
            StepInfo(
                id = "st-1", kind = StepLane.THINK, label = "", summary = "First line\nSecond line",
                output = "", items = emptyList(), running = false, failed = false, durationMs = 1200.0,
            ),
        )
        assertEquals(StepKind.THINK, thinkStep.k)
        assertEquals("Thought", thinkStep.v)
        assertEquals("First line", thinkStep.o)
        assertEquals("First line\nSecond line", thinkStep.out)

        val failedRun = Step.of(
            StepInfo(
                id = "st-2", kind = StepLane.RUN, label = "Ran", summary = "cargo test",
                output = "exit 1", items = listOf("a", "b"), running = false, failed = true, durationMs = 500.0,
            ),
        )
        assertEquals(StepKind.RUN, failedRun.k)
        assertEquals("Failed", failedRun.m)
        assertEquals(listOf("a", "b"), failedRun.list)

        val turn = Turn.of(
            TurnInfo(
                id = "t-1", prompt = "Hello", sender = null, steps = emptyList(),
                answer = "World", answerBlocks = emptyList(), running = false, queued = false,
                status = "completed", startedAtMs = 1_700_000_000_000.0, durationMs = 2340.0,
            ),
        )
        assertEquals("Hello", turn.u)
        assertEquals(2.3, turn.worked!!, 0.001)
        assertNull(turn.live)
    }

    @Test
    fun sampleDataLoadParsesBundledAssetCleanly() {
        val assetFile = resolveSampleDataFile()
        val assets = mock(AssetManager::class.java)
        `when`(assets.open("sample-data.json")).thenAnswer { FileInputStream(assetFile) }
        val ctx = mock(Context::class.java)
        `when`(ctx.assets).thenReturn(assets)

        val data = SampleData.load(ctx)
        assertTrue(data.computers.isNotEmpty())
        assertTrue(data.chats.isNotEmpty())
        assertTrue(data.computers.any { it.id == "todo" && it.isCloud })
        assertTrue(data.computers.any { it.id == "mac" && !it.isCloud })
        assertTrue(data.chats.any { it.id == "c1" && it.c == "todo" && it.st == ChatState.DONE })
        assertTrue(data.chats.any { it.id == "c3" && it.st == ChatState.APPROVAL })
        assertTrue(data.shapes.isNotEmpty())
        assertTrue(data.shapeOrder.isNotEmpty())
        assertTrue(data.quietColors.isNotEmpty())
    }

    companion object {
        fun resolveSampleDataFile(): File {
            val candidates = listOf(
                File("src/main/assets/sample-data.json"),
                File("app/src/main/assets/sample-data.json"),
            )
            return candidates.firstOrNull { it.isFile }
                ?: error("Could not locate sample-data.json from ${File(".").absolutePath}")
        }
    }
}
