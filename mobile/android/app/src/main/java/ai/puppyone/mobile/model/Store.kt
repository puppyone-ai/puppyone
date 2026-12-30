package ai.puppyone.mobile.model

import ai.puppyone.mobile.Notifications
import uniffi.po_mobile.FilesState
import uniffi.po_mobile.AccountInfo
import uniffi.po_mobile.AccountState
import uniffi.po_mobile.ApprovalDecision
import uniffi.po_mobile.Change
import uniffi.po_mobile.ComputerAgentsInfo
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.po_mobile.LoadState
import uniffi.po_mobile.Mobile
import uniffi.po_mobile.MobileAgents
import uniffi.po_mobile.PersonalIssue
import uniffi.po_mobile.SpaceInfo
import uniffi.po_mobile.debugDemoAgents
import android.annotation.SuppressLint
import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.text.DateFormat
import java.util.Date

/** Where the phone can go. The stack lives in the store so actions (send a new chat, open a file) can navigate. */
sealed interface Route {
    data class ChatR(val id: String) : Route
    data class ComputerR(val cid: String) : Route
    data class FolderR(val cid: String, val path: List<String>) : Route
    data class FileR(val cid: String, val path: List<String>) : Route
    data class CommitR(val cid: String, val id: String) : Route
    data class DiffR(val cid: String, val commit: String?, val path: String) : Route
    data class TerminalR(val cid: String, val folder: String?) : Route
    data class NewChatR(val cid: String? = null, val folder: String? = null, val text: String = "") : Route
    data object Computers : Route
    class NewComputer : Route {
        internal val form = ComputerCreation()
    }
    data object UseOwnComputer : Route
    data object Settings : Route
}

enum class ComputerTab(val label: String) { CHATS("Chats"), FILES("Files"), SCREEN("Screen"), HISTORY("History"), SETTINGS("Settings") }
enum class Appearance(val label: String) { SYSTEM("System"), LIGHT("Light"), DARK("Dark") }

/**
 * The app's state and every action. The app reads the shared Rust core (the same account, computers and sessions
 * as desktop); previews and tests run on the sample data, worked by a small simulation.
 */
@SuppressLint("StaticFieldLeak")
class Store private constructor(private val ctx: Context, val isSample: Boolean) {
    companion object {
        @Volatile private var instance: Store? = null
        fun get(ctx: Context): Store = instance ?: synchronized(this) { instance ?: Store(ctx.applicationContext, false).also { instance = it; it.start() } }
        /** Previews and tests. */
        fun sample(ctx: Context): Store = Store(ctx.applicationContext, true).also { it.start() }
        /**
         * Debug-only isolated store driven by Rust bridge's scripted `MobileAgents`
         * demo (`--es byo_demo <menu|waking|device-code>`), never touching the
         * signed-in account or real cloud computers.
         */
        fun byoDemo(ctx: Context, mode: String): Store =
            Store(ctx.applicationContext, false).also { it.startByoDemo(mode) }
    }

    private val scope = MainScope()
    private val data = SampleData.load(ctx)

    /** The core; `null` when this store runs on the sample data (or the build has no account service). */
    private var backend: Backend = if (isSample) Backend.Sample else Backend.CoreBackend(null)
    val core: Mobile? get() = (backend as? Backend.CoreBackend)?.client
    val capabilities get() = backend.capabilities
    private val prefs = if (isSample) null else ctx.getSharedPreferences("mobile-preferences", Context.MODE_PRIVATE)
    private var pushToken: String? = null
    private var pushRevision = 0L
    private var signingOut = false
    var pushReady = false
        private set
    private var retiring = mutableSetOf<String>()
    var account by mutableStateOf<AccountInfo?>(null)
    /** The sign-in page to show while the core waits for its callback. */
    var signInUrl by mutableStateOf<String?>(null)
    val personal = PersonalDirectory()
    var personalIssue by mutableStateOf<PersonalIssue?>(null)
    val loadingSessions = mutableStateMapOf<String, Boolean>()
    var loadState by mutableStateOf<LoadState>(LoadState.Idle)
    val spaces = mutableStateListOf<SpaceInfo>()
    var startError by mutableStateOf<String?>(null)
    /** Chats the core is following now, by chat id. */
    private val open = mutableMapOf<String, ChatReader>()
    /** Each computer's files: closed, opening (with desktop's stage line), open or failed. */
    val filesState = mutableStateMapOf<String, FilesState>()
    /** Each computer's live screen while a view shows it. */
    private val screens = mutableMapOf<String, ai.puppyone.mobile.ui.ScreenFeed>()
    fun screen(cid: String) = screens.getOrPut(cid) { ai.puppyone.mobile.ui.ScreenFeed(cid) }
    /** Personal BYO CLI controller (Claude Code, Codex, Copilot, …) backed by core. */
    var personalAgents: MobileAgents? = null
        private set
    val computerAgents = mutableStateMapOf<String, ComputerAgentsInfo>()
    var copiedDeviceCode by mutableStateOf<String?>(null)

    var signedIn by mutableStateOf(isSample)
    var userName by mutableStateOf(if (isSample) data.userName else "")
    var userEmail by mutableStateOf(if (isSample) data.userEmail else "")
    val hasPlan get() = isSample
    val planName = data.planName
    val planUsed = data.planUsed
    val planResets = data.planResets
    val shapes = data.shapes
    val shapeOrder = data.shapeOrder
    val quietColors = data.quietColors

    val computers = mutableStateListOf<Computer>().apply { if (isSample) addAll(data.computers) }
    val chats = mutableStateListOf<Chat>().apply { if (isSample) addAll(data.chats) }
    val fs = mutableStateMapOf<String, List<FileNode>>().apply { if (isSample) putAll(data.fs) }
    val commits = mutableStateMapOf<String, List<Commit>>().apply { if (isSample) putAll(data.commits) }
    val changes = if (isSample) data.changes else emptyMap()
    val diffs = if (isSample) data.diffs else emptyMap()
    val bodies = if (isSample) data.bodies else emptyMap()

    private fun start() {
        if (isSample) { startSampleWork(); return }
        backend = Backend.CoreBackend(Core.start(ctx, CoreEvents(::apply)))
        if (core == null) startError = "This build has no account service."
        // The broker may have finished restoring before CoreEvents was attached.
        apply(Change.Account)
        apply(Change.Computers)
        personalAgents = core?.agents(AgentsListener(ctx, ::refreshAgents) { cid, code ->
            copiedDeviceCode = code
            refreshAgents(cid)
        })
    }

    private fun startByoDemo(mode: String) {
        val cid = "demo-studio"
        signedIn = true
        userName = "Demo"
        userEmail = "demo@puppyone.local"
        computers.add(
            Computer(
                id = cid,
                name = "Studio (Demo)",
                shape = "monitor",
                color = "#5D7D9C",
                kind = "cloud",
                status = Status.RUNNING,
                size = "4 vCPU · 8 GB",
                region = "us-west",
                hw = null,
                seen = null,
                folders = listOf("puppyone", "docs"),
            ),
        )
        personalAgents = debugDemoAgents(
            mode,
            cid,
            AgentsListener(ctx, ::refreshAgents, openUrls = false) { id, code ->
                copiedDeviceCode = code
                refreshAgents(id)
            },
        )
        refreshAgents(cid)
    }

    // MARK: the core's changes

    private fun apply(change: Change) {
        val core = core ?: return
        when (change) {
            is Change.AccountReset -> {
                signedIn = false
                clearAccount()
            }
            is Change.Account -> {
                val a = core.account()
                account = a
                val wasIn = signedIn
                signedIn = a.state == AccountState.SIGNED_IN || a.state == AccountState.OFFLINE
                a.email?.let { email -> userEmail = email; userName = email.substringBefore('@').replaceFirstChar { it.uppercase() } }
                if (signedIn && !wasIn) syncPush()
                if (!signedIn && wasIn && a.state != AccountState.RESTORING) {
                    clearAccount()
                }
            }
            is Change.OpenUrl -> signInUrl = change.url
            is Change.CloseBrowser -> signInUrl = null
            is Change.Computers -> {
                loadState = core.loadState()
                spaces.clear(); spaces.addAll(core.spaces())
                val known = computers.map { it.id }.toSet()
                val snapshot = core.machineSnapshot()
                personalIssue = snapshot.personalIssue
                val next = snapshot.cloud.map { Computer.of(it) } + personal.apply(snapshot.personal)
                for (old in computers.filter { it.personal }) {
                    val c = next.firstOrNull { it.id == old.id && it.registration == old.registration }
                    if (c?.status?.isUp != true) {
                        screens.remove(old.id)?.close()
                        tookOver.remove(old.id)
                    }
                    val lost = old.folders - c?.folders.orEmpty().toSet()
                    val paths = old.folderLabels.keys - c?.folderLabels.orEmpty().keys
                    val removed = chats.filter { it.c == old.id && (c == null || it.f in lost) }.map { it.id }.toSet()
                    removed.forEach { open.remove(it)?.leave() }
                    chats.removeAll { it.id in removed }
                    if (c == null) filesState.remove(old.id)
                    stack.removeAll { route -> when (route) {
                        is Route.ChatR -> route.id in removed
                        is Route.ComputerR -> route.cid == old.id && c == null
                        is Route.FolderR -> route.cid == old.id && (c == null || route.path.firstOrNull() in paths)
                        is Route.FileR -> route.cid == old.id && (c == null || route.path.firstOrNull() in paths)
                        is Route.NewChatR -> route.cid == old.id && (c == null || route.folder in lost)
                        else -> false
                    } }
                    if (c == null || c.folderLabels != old.folderLabels) filesState.remove(old.id)
                }
                computers.clear(); computers.addAll(next)
                val ids = next.map { it.id }.toSet()
                loadingSessions.keys.retainAll(ids)
                for (ch in chats.filter { it.c !in ids }) open.remove(ch.id)?.leave()
                chats.removeAll { it.c !in ids }
                next.filter { it.isCloud && it.id !in known }.forEach { core.loadSessions(it.id) }
            }
            is Change.SessionLoading -> {
                val id = change.computerId
                if (computer(id) != null && core.sessionsLoading(id)) loadingSessions[id] = true
                else loadingSessions.remove(id)
            }
            is Change.Sessions -> applySessions(core, change.computerId)
            is Change.Files -> filesState[change.computerId] = core.filesState(change.computerId)
        }
    }

    private fun clearAccount() {
        pushRevision++
        signingOut = false
        pushReady = false
        retiring.clear()
        userName = ""; userEmail = ""
        tookOver.clear(); screenExpanded = false; computerTab.clear(); terminal.clear()
        open.values.forEach { it.leave() }; open.clear()
        personal.apply(emptyList()); personalIssue = null
        loadingSessions.clear()
        stack.clear(); computers.clear(); chats.clear(); spaces.clear(); filesState.clear()
        screens.values.forEach { it.close() }; screens.clear()
        computerAgents.clear(); copiedDeviceCode = null
        loadState = LoadState.Idle
        Notifications.clear(ctx)
    }

    /** Opens the computer's files unless they're open; [again] reopens them. */
    fun openFiles(cid: String, again: Boolean = false) {
        val core = core ?: return
        if (computer(cid)?.personal == true) {
            filesState[cid] = FilesState.Ready
            return
        }
        core.openFiles(cid, again)
        filesState[cid] = core.filesState(cid)
    }

    /** Chats started here keep their own id once their session exists; open chats keep their turns. */
    private fun applySessions(core: Mobile, cid: String) {
        val rows = core.sessions(cid)
        if (!signedIn || computer(cid) == null) return
        val local = chats.filter { it.c == cid && it.id.startsWith("new-") &&
            (it.sessionId == null || it.id in open || rows.any { row -> row.id == it.sessionId }) }.map { ch ->
            val row = rows.firstOrNull { it.id == ch.sessionId }
            if (row == null) ch else {
                val summary = Chat.of(row)
                val base = if (ch.id in open) ch else ch.copy(st = summary.st, approvalId = null)
                base.copy(updated = summary.updated, tm = summary.tm.ifEmpty { ch.tm })
            }
        }
        val claimed = local.mapNotNull { it.sessionId }.toSet()
        val keep = chats.filter { it.c == cid && it.id in open && !it.id.startsWith("new-") && rows.none { row -> row.id == it.id } }
        val fresh = rows.filter { it.id !in claimed }.map { row ->
            val next = Chat.of(row)
            val old = chats.firstOrNull { it.id == next.id }
            if (old != null && open.containsKey(old.id)) old.copy(updated = next.updated, tm = next.tm) else next
        }
        chats.removeAll { it.c == cid }
        chats.addAll(local + fresh + keep)
        val sorted = chats.sortedByDescending { it.updated ?: Long.MAX_VALUE }
        chats.clear(); chats.addAll(sorted)
    }

    /** Scoped to the visible Chats tab. Never let a late read replace a newer page or an open chat. */
    suspend fun loadServerChats(c: Computer, folder: String) {
        fun valid(): Boolean {
            val current = computer(c.id) ?: return false
            return signedIn && !signingOut && current.personal && current.registration == c.registration && current.canSend(folder)
        }
        if (!valid()) return
        val page = try {
            personal.grant(c.id, folder, true).sessions()
        } catch (denied: uniffi.po_mobile.MobileException.DirectoryDenied) {
            currentCoroutineContext().ensureActive()
            if (valid()) {
                val revoked = chats.filter { it.c == c.id && it.f == folder && it.sessionId != null }.map { it.id }.toSet()
                revoked.forEach { open.remove(it)?.leave() }
                chats.removeAll { it.id in revoked }
                stack.removeAll { it is Route.ChatR && it.id in revoked }
            }
            throw denied
        }
        currentCoroutineContext().ensureActive()
        if (!valid()) return
        val rows = page.rows
        val projects = buildMap {
            page.projects.forEachIndexed { rank, project ->
                project.sessions.forEachIndexed { position, id ->
                    put(id, ServerProject(project.id, project.name, rank, position))
                }
            }
        }
        val old = chats.filter { it.c == c.id && it.f == folder && it.sessionId != null }.associateBy { it.sessionId }
        val next = rows.filter { it.computerId == c.id }.distinctBy { it.id }.map { row ->
            val prior = old[row.id]
            if (prior != null && prior.id in open) prior.copy(serverProject = projects[row.id])
            else Chat.of(row).copy(
                id = prior?.id ?: "${c.id}:$folder:${row.id}", f = folder, a = row.agentId, sessionId = row.id,
                serverProject = projects[row.id],
            )
        }
        val seen = next.mapNotNull { it.sessionId }.toSet()
        chats.removeAll { it.c == c.id && it.f == folder && it.sessionId != null &&
            (it.sessionId in seen || (it.id !in open && page.complete)) }
        chats.addAll(next)
        chats.sortByDescending { it.updated ?: Long.MAX_VALUE }
    }

    /** Signed in with the computers loaded (sample: always). */
    val askForNotifications get() = isSample || (account?.state == AccountState.SIGNED_IN && loadState == LoadState.Ready)

    /** Pull to refresh: the computers, then each one's sessions. */
    fun reload() {
        val core = core ?: return
        if (!signedIn) return
        core.refresh()
        for (id in open.keys.toList()) {
            val chat = chat(id) ?: continue
            val saved = chat.sessionId != null || !id.startsWith("new-")
            if (saved && (chat.st == ChatState.DONE || chat.st == ChatState.WORKING || chat.st == ChatState.APPROVAL || chat.st == ChatState.QUEUED)) {
                if (open[id]?.live?.refreshHistory() != true && chat.st == ChatState.DONE && chat.error == null) {
                    closeChat(id)
                    openChat(id)
                }
            }
        }
        computers.filter { it.isCloud }.forEach { core.loadSessions(it.id) }
    }

    // MARK: personal BYO agents

    fun agentsInfo(cid: String): ComputerAgentsInfo? {
        if (computer(cid)?.personal == true) return null
        computerAgents[cid]?.let { return it }
        val pa = personalAgents ?: return null
        val name = computer(cid)?.name ?: "Cloud Computer"
        return pa.computerInfo(cid, name)
    }

    fun refreshAgents(cid: String) {
        val pa = personalAgents ?: return
        val name = computer(cid)?.name ?: "Cloud Computer"
        computerAgents[cid] = pa.computerInfo(cid, name)
    }

    fun probeAgents(cid: String) {
        if (computer(cid)?.personal == true) return
        val pa = personalAgents ?: return
        pa.probeStatus(cid)
        refreshAgents(cid)
    }

    fun selectPersonalAgent(cid: String, cliId: String?, model: String? = null, effort: String? = null) {
        if (computer(cid)?.personal == true) return
        val pa = personalAgents ?: return
        pa.selectAgent(cid, cliId, model, effort)
        refreshAgents(cid)
    }

    fun requestCliSignIn(cid: String, cliId: String) {
        val pa = personalAgents ?: return
        pa.requestSignIn(cid, cliId)
        refreshAgents(cid)
    }

    fun reopenCliSignIn(cid: String) {
        val pa = personalAgents ?: return
        pa.reopenSignIn(cid)
        refreshAgents(cid)
    }

    fun retryCli(cid: String, cliId: String) {
        val pa = personalAgents ?: return
        pa.retry(cid, cliId)
        refreshAgents(cid)
    }

    fun cancelCliSignIn(cid: String) {
        val pa = personalAgents ?: return
        pa.cancelSignIn(cid)
        refreshAgents(cid)
    }

    // MARK: open chats

    /** The chat came on screen: follow it (its history, then live). */
    fun openChat(id: String) {
        val core = core ?: return
        retiring.remove(id)
        if (open.containsKey(id)) return
        val ch = chat(id) ?: return
        val session = ch.sessionId ?: if (ch.id.startsWith("new-")) null else ch.id
        val cliId = ch.a.takeIf { it != Agent.PUPPY.key }
        runCatching {
            val events = ChatListener(id, ::refreshChat)
            if (ch.c.startsWith("device:")) personal.grant(ch.c, ch.f, true).openChat(
                session, uniffi.po_mobile.ServerAgentChoice(ch.a, ch.model, ch.effort, ch.serverMode), events,
            )
            else core.openChat(ch.c, session, cliId, ch.model, ch.effort, events)
        }
            .onSuccess { live ->
                open[id] = ChatReader(scope, live) { snapshot -> applyChat(id, snapshot) }
                refreshChat(id)
            }
            .onFailure { e -> editChat(id) { it.copy(error = e.message) } }
    }

    /** The chat left the screen; one that is still working keeps being followed. */
    fun closeChat(id: String) {
        val live = open[id] ?: return
        if (chat(id)?.st in setOf(ChatState.WORKING, ChatState.APPROVAL, ChatState.QUEUED)) {
            retiring.add(id)
            return
        }
        retiring.remove(id)
        live.leave(); open.remove(id)
    }

    fun refreshChat(id: String) { open[id]?.refresh() }

    private fun applyChat(id: String, snapshot: ChatSnapshot) {
        val ch = chat(id) ?: return
        val next = snapshot.applyTo(ch)
        val st = next.st
        editChat(id) { next }
        if (st == ChatState.DONE && id in retiring) closeChat(id)
        sync()
        if (ch.st == ChatState.WORKING && st == ChatState.DONE && next.error == null) {
            Notifications.finished(ctx, this, next)
            core?.loadSessions(next.c)
        }
    }

    val stack = mutableStateListOf<Route>()
    val folded = mutableStateListOf("p44", "issues")
    var appearance by mutableStateOf(Appearance.SYSTEM)
    var notifyFinish by mutableStateOf(prefs?.getBoolean("finished", true) ?: true)
    var notifyNeedsMe by mutableStateOf(prefs?.getBoolean("approvals", true) ?: true)
    var notifySleepWake by mutableStateOf(false)
    val tookOver = mutableStateListOf<String>()
    fun toggleInput(cid: String) {
        val enable = cid !in tookOver
        if (!isSample && !screen(cid).enableInput(enable) && enable) return
        if (enable) tookOver.add(cid) else tookOver.remove(cid)
    }
    fun stopInput() { tookOver.toList().forEach(::toggleInput) }
    var screenExpanded by mutableStateOf(false)
    val createProgress = mutableStateMapOf<String, Float>()
    val terminal = mutableStateMapOf<String, List<String>>()
    val computerTab = mutableStateMapOf<String, ComputerTab>()
    private var monitor: kotlinx.coroutines.Job? = null
    var foreground = true
        set(value) {
            field = value
            monitor?.cancel()
            if (value && !isSample) monitor = scope.launch {
                while (true) {
                    delay(30_000)
                    if (signedIn && !signingOut) core?.refreshPersonal()
                }
            }
        }
    private var counter = 0

    // MARK: lookups

    fun computer(id: String) = computers.firstOrNull { it.id == id }
    fun chat(id: String) = chats.firstOrNull { it.id == id }
    fun chatsOn(cid: String) = chats.filter { it.c == cid }
    fun isBusy(cid: String) = chats.any { it.c == cid && it.st == ChatState.WORKING }
    fun node(cid: String, path: List<String>): FileNode? {
        var kids = fs[cid] ?: return null
        var found: FileNode? = null
        for (p in path) {
            found = kids.firstOrNull { it.n == p } ?: return null
            kids = found.kids ?: emptyList()
        }
        return found
    }
    fun rootFolders(cid: String) = fs[cid] ?: emptyList()

    /** The chat whose cloud computer's screen hangs around the camera (the chat on top of the stack). */
    val screenChat: Chat?
        get() {
            val r = stack.lastOrNull() as? Route.ChatR ?: return null
            val ch = chat(r.id) ?: return null
            val c = computer(ch.c) ?: return null
            return if (c.isCloud && c.status != Status.CREATING) ch else null
        }

    fun push(r: Route) {
        if (r is Route.TerminalR && !capabilities.terminal) return
        if (r is Route.NewComputer && !capabilities.provisioning) return
        stack.add(r)
    }
    fun pop() { if (stack.isNotEmpty()) stack.removeAt(stack.lastIndex) }

    private fun idx(id: String) = chats.indexOfFirst { it.id == id }.takeIf { it >= 0 }
    private fun cidx(id: String) = computers.indexOfFirst { it.id == id }.takeIf { it >= 0 }
    private fun nextId(p: String) = "$p${++counter}"
    private val nowLabel get() = DateFormat.getTimeInstance(DateFormat.SHORT).format(Date())

    private fun editChat(id: String, f: (Chat) -> Chat) { idx(id)?.let { chats[it] = f(chats[it]) } }
    private fun editTurn(id: String, f: (Turn) -> Turn) = editChat(id) { ch ->
        if (ch.turns.isEmpty()) ch else ch.copy(turns = ch.turns.dropLast(1) + f(ch.turns.last()))
    }
    private fun editComputer(id: String, f: (Computer) -> Computer) { if (capabilities.computerAdmin) cidx(id)?.let { computers[it] = f(computers[it]) } }

    // MARK: chats

    /** The Agents a chat on this computer can run: Hosted Puppyone Agent plus Personal BYO CLIs from core. */
    fun agents(cid: String?): List<Agent> {
        if (isSample) return Agent.entries
        val list = mutableListOf(Agent.PUPPY)
        val info = cid?.let(::agentsInfo)
        if (info != null && !info.unsupported) {
            info.clis.forEach { cli ->
                val a = Agent.of(agentKey(cli.id))
                if (a !in list) list += a
            }
        }
        return list
    }

    fun newChat(cid: String, folder: String?, agent: Agent, model: String?, text: String, effort: String? = null, mode: String? = null): String {
        val id = if (isSample) nextId("n") else "new-${java.util.UUID.randomUUID()}"
        chats.add(0, Chat(id, cid, folder, agent.key, model, if (text.isEmpty()) "New chat" else text.take(28), "Now", ChatState.DRAFT, emptyList(), effort = effort, serverMode = mode))
        if (text.isNotEmpty() && !send(id, text)) {
            closeChat(id)
            chats.removeAll { it.id == id }
        }
        return id
    }

    /** Local acceptance only. Host activity arrives through the reader. */
    fun send(chatId: String, text: String, attachments: List<String> = emptyList()): Boolean {
        if (!isSample) {
            val target = chat(chatId) ?: return false
            if (!signedIn || signingOut || target.teammate || computer(target.c)?.canSend(target.f) != true) return false
            if (attachments.isNotEmpty()) {
                editChat(chatId) { it.copy(error = "Attachments are not supported.") }
                return false
            }
            editChat(chatId) { it.copy(t = if (it.turns.isEmpty() || it.t == "New chat") text.take(40) else it.t, updated = System.currentTimeMillis(), tm = "Now") }
            openChat(chatId)
            val reader = open[chatId] ?: return false
            val accepted = runCatching { reader.live.send(text) }
                .onSuccess { editChat(chatId) { it.copy(error = null) } }
                .onFailure { e -> editChat(chatId) { it.copy(error = e.message ?: "Couldn’t send.") } }
            refreshChat(chatId)
            return accepted.isSuccess
        }
        val ch = chat(chatId) ?: return false
        val c = computer(ch.c) ?: return false
        val title = if (ch.turns.isEmpty() || ch.t == "New chat") text.take(28) else ch.t
        if (c.status == Status.OFFLINE) {
            editChat(chatId) { it.copy(t = title, st = ChatState.QUEUED, turns = it.turns + Turn(text, queued = true, startedAt = null, attachments = attachments)) }
            return true
        }
        editChat(chatId) { it.copy(t = title, st = ChatState.WORKING, tm = "Now", turns = it.turns + Turn(text, attachments = attachments)) }
        val script = genericScript(chat(chatId)!!, text)
        if (c.status == Status.ASLEEP || c.status == Status.WAKING) {
            wake(c.id)
            scope.launch { delay(6000); run(chatId, script) }
        } else run(chatId, script)
        sync()
        return true
    }

    fun retryRefused(chatId: String, requestId: String) {
        val target = chat(chatId) ?: return
        if (!signedIn || signingOut || target.teammate || computer(target.c)?.canSend(target.f) != true) return
        val live = open[chatId]?.live ?: return
        runCatching { live.retryRefused(requestId) }
            .onSuccess { refreshChat(chatId) }
            .onFailure { e -> editChat(chatId) { it.copy(error = e.message ?: "Couldn’t send.") } }
    }

    fun stop(chatId: String) {
        if (!isSample) { open[chatId]?.live?.stop(); refreshChat(chatId); return }
        val ch = chat(chatId) ?: return
        if (ch.st != ChatState.WORKING || ch.turns.isEmpty()) return
        editTurn(chatId) { t ->
            t.copy(steps = t.steps.map { if (it.live) it.copy(live = false, m = "stopped") else it }, a = t.a + Block("note", "Stopped."), worked = elapsed(t))
        }
        editChat(chatId) { it.copy(st = ChatState.DONE, tm = nowLabel) }
        running.remove(chatId)
        sync()
    }

    fun decide(chatId: String, d: Decision, requestId: String? = null) {
        if (!isSample) {
            val current = chat(chatId) ?: return
            val request = requestId?.takeIf { it == current.approvalId } ?: return
            if (current.approvalActions?.permits(d) != true) return
            open[chatId]?.live?.approve(request, when (d) { Decision.ONCE -> ApprovalDecision.ONCE; Decision.ALWAYS -> ApprovalDecision.ALWAYS; Decision.DENY -> ApprovalDecision.DENY })
            refreshChat(chatId)
            return
        }
        val ch = chat(chatId) ?: return
        val ask = ch.turns.lastOrNull()?.ask
        if (ch.st != ChatState.APPROVAL || ask == null) return
        editTurn(chatId) { it.copy(ask = null) }
        if (d == Decision.ALWAYS) editChat(chatId) { it.copy(alwaysAllow = true) }
        if (d == Decision.DENY) {
            editTurn(chatId) { it.copy(a = it.a + Block("p", "好，没推。分支还在 `fix/windows-build`，想推的时候再叫我。")) }
            editChat(chatId) { it.copy(st = ChatState.DONE, tm = nowLabel) }
            sync()
            return
        }
        editChat(chatId) { it.copy(st = ChatState.WORKING) }
        run(chatId, listOf(
            Sim.StepS(Step(StepKind.RUN, "Ran", ask.cmd, out = "To github.com:puppyone/puppyone.git\n * [new branch]      fix/windows-build -> fix/windows-build"), 2.4),
            Sim.Think(1.2),
            Sim.Answer(listOf(Block("p", "推上去了：`fix/windows-build` 已经在 GitHub 上，别人现在能看到这个分支。"))),
        ))
        sync()
    }

    fun renameChat(id: String, name: String) { if (capabilities.chatEditing && name.isNotBlank()) editChat(id) { it.copy(t = name) } }
    fun deleteChat(id: String) {
        if (!capabilities.chatEditing) return
        chats.removeAll { it.id == id }
        stack.removeAll { it == Route.ChatR(id) }
        sync()
    }
    fun setAgent(id: String, agent: Agent, model: String?, effort: String? = null) {
        val cliId = agent.key.takeIf { it != Agent.PUPPY.key }
        if (!isSample) {
            openChat(id)
            if (open[id]?.live?.choose(cliId, model, effort) != true) return
        }
        editChat(id) { it.copy(a = agent.key, model = model, effort = effort) }
        val cid = chat(id)?.c ?: return
        if (!isSample) {
            selectPersonalAgent(cid, agent.key.takeIf { it != Agent.PUPPY.key }, model, effort)
        }
    }

    // MARK: simulation

    sealed interface Sim {
        data class Think(val s: Double) : Sim
        data class StepS(val step: Step, val s: Double) : Sim
        data class Answer(val blocks: List<Block>) : Sim
        data class AskS(val ask: Ask) : Sim
    }
    private val running = mutableSetOf<String>()

    private fun elapsed(t: Turn) = t.startedAt?.let { (System.currentTimeMillis() - it) / 1000.0 } ?: (t.worked ?: 0.0)

    private fun run(chatId: String, script: List<Sim>) {
        running.add(chatId)
        scope.launch {
            for (ev in script) {
                val ch = chat(chatId) ?: return@launch
                if (chatId !in running) return@launch
                val t0 = elapsed(ch.turns.last())
                when (ev) {
                    is Sim.Think -> {
                        delay((ev.s * 1000).toLong())
                        editTurn(chatId) { it.copy(tl = it.tl + Span("think", t0, t0 + ev.s, "Thinking")) }
                    }
                    is Sim.StepS -> {
                        val st = ev.step.copy(live = true, v = if (ev.step.v == "Ran") "Running" else ev.step.v)
                        editTurn(chatId) { it.copy(steps = it.steps + st) }
                        sync()
                        delay((ev.s * 1000).toLong())
                        if (chatId !in running) return@launch
                        editTurn(chatId) { t ->
                            t.copy(
                                steps = t.steps.map {
                                    if (it.key != st.key) it else it.copy(live = false, v = if (it.v == "Running") "Ran" else it.v, m = it.m ?: fmtSeconds(Math.round(ev.s * 10) / 10.0))
                                },
                                tl = t.tl + Span(st.k.name.lowercase(), t0, t0 + ev.s, "${ev.step.v} ${st.o}"),
                            )
                        }
                    }
                    is Sim.Answer -> editTurn(chatId) { it.copy(a = it.a + ev.blocks) }
                    is Sim.AskS -> {
                        if (ch.alwaysAllow) continue
                        editTurn(chatId) { it.copy(ask = ev.ask) }
                        editChat(chatId) { it.copy(st = ChatState.APPROVAL) }
                        running.remove(chatId)
                        sync()
                        return@launch
                    }
                }
            }
            editTurn(chatId) { it.copy(worked = Math.round(elapsed(it) * 10) / 10.0, live = null) }
            editChat(chatId) { it.copy(st = ChatState.DONE, tm = nowLabel) }
            running.remove(chatId)
            chat(chatId)?.let { Notifications.finished(ctx, this@Store, it) }
            sync()
        }
    }

    private fun genericScript(ch: Chat, text: String): List<Sim> {
        val c = computer(ch.c)
        val folder = ch.f?.let { node(ch.c, it.split("/")) }
        val kids = folder?.kids ?: rootFolders(ch.c)
        val files = kids.count { !it.isFolder }
        val dirs = kids.count { it.isFolder }
        val listing = kids.joinToString("\n") { if (it.isFolder) "${it.n}/" else it.n }
        return listOf(
            Sim.Think(1.4),
            Sim.StepS(Step(StepKind.EXPLORE, "Listed", "/" + (ch.f ?: "~")), 0.5),
            Sim.StepS(Step(StepKind.RUN, "Ran", "ls", out = listing.ifEmpty { "(empty)" }), 0.9),
            Sim.Think(1.2),
            Sim.Answer(listOf(
                Block("p", "收到：「$text」"),
                Block("p", "我在 **${c?.name ?: ""}** 的 `${ch.folderName}` 里看了一下：$files 个文件、$dirs 个文件夹。接下来从哪个开始？"),
            )),
        )
    }

    /** The sample's working chat finishes its build; Codex keeps waiting for you. */
    private fun startSampleWork() {
        for (ch in chats.filter { it.st == ChatState.WORKING }) {
            val total = ch.turns.last().total ?: 60.0
            editTurn(ch.id) { it.copy(startedAt = System.currentTimeMillis() - (total * 1000).toLong()) }
            running.add(ch.id)
            scope.launch {
                delay(14_000)
                val cur = chat(ch.id) ?: return@launch
                if (cur.st != ChatState.WORKING) return@launch
                editTurn(ch.id) { t ->
                    val i = t.steps.indexOfLast { it.live }
                    if (i < 0) t else t.copy(steps = t.steps.mapIndexed { j, s ->
                        if (j != i) s else s.copy(live = false, v = "Ran", m = "${(elapsed(t) - 24).toInt()} s",
                            out = "vite v6.0.3 building for production…\n✓ 38 modules transformed.\ndist/index.html   1.2 kB\n✓ built in 2.1 s")
                    })
                }
                run(ch.id, listOf(
                    Sim.Think(3.0),
                    Sim.Answer(listOf(Block("p", "网页做好了：`健身/我的健身.html` 现在按周画出训练量，最近 8 周从 **40 kg** 涨到 **82 kg**。打开 Files 里的这个文件就能看。"))),
                ))
            }
        }
    }

    // MARK: computers

    fun wake(cid: String) {
        if (!capabilities.computerAdmin || computer(cid)?.status != Status.ASLEEP) return
        editComputer(cid) { it.copy(status = Status.WAKING) }
        scope.launch { delay(6000); editComputer(cid) { it.copy(status = Status.RUNNING) } }
    }
    fun sleep(cid: String) { if (capabilities.computerAdmin && computer(cid)?.isCloud == true) editComputer(cid) { it.copy(status = Status.ASLEEP) } }
    fun restart(cid: String) {
        if (!capabilities.computerAdmin) return
        editComputer(cid) { it.copy(status = Status.RESTARTING) }
        chats.filter { it.c == cid && it.st == ChatState.WORKING }.forEach { stop(it.id) }
        scope.launch { delay(4000); editComputer(cid) { it.copy(status = Status.RUNNING) } }
    }
    fun renameComputer(cid: String, name: String) { if (name.isNotBlank()) editComputer(cid) { it.copy(name = name) } }
    fun setLook(cid: String, shape: String, color: String) = editComputer(cid) { it.copy(shape = shape, color = color) }
    fun setSleepAfter(cid: String, v: String) = editComputer(cid) { it.copy(sleepAfter = v) }
    fun deleteComputer(cid: String) {
        if (!capabilities.computerAdmin) return
        computers.removeAll { it.id == cid }
        chats.removeAll { it.c == cid }
        stack.removeAll {
            when (it) {
                is Route.ComputerR -> it.cid == cid; is Route.FolderR -> it.cid == cid; is Route.FileR -> it.cid == cid
                is Route.CommitR -> it.cid == cid; is Route.DiffR -> it.cid == cid; is Route.TerminalR -> it.cid == cid
                else -> false
            }
        }
        sync()
    }

    fun provision(route: Route.NewComputer, name: String, shape: String, color: String, size: String, region: String) {
        val service = backend
        val organization = spaces.creationDestination(route.form.selected)?.id
        fun current() = stack.lastOrNull() === route && signedIn && !signingOut && service === backend &&
            capabilities.provisioning && (!capabilities.requiresOrganization ||
                organization != null && spaces.creationDestination(route.form.selected)?.id == organization)
        scope.launch {
            route.form.submit(
                prepare = { service.prepareCreation(it, organization, name, shape, color) },
                current = ::current,
                create = { intent ->
                    when (service) {
                        Backend.Sample -> createComputer(intent.name, intent.shape, intent.color, size, region)
                        is Backend.CoreBackend -> service.provision(intent).also { if (current()) apply(Change.Computers) }
                    }
                },
                created = { id ->
                    if (computer(id) != null) {
                        pop()
                        if (stack.lastOrNull() == Route.Computers) pop()
                        push(Route.ComputerR(id))
                    }
                },
            )
        }
    }

    internal fun createComputer(name: String, shape: String, color: String, size: String, region: String): String {
        check(backend === Backend.Sample)
        val id = nextId("m")
        computers.add(Computer(id, name, shape, color, "cloud", Status.CREATING, size, region, null, null, listOf("workspace")))
        fs[id] = listOf(FileNode("workspace", "Now", null, emptyList()))
        createProgress[id] = 0f
        scope.launch {
            for (i in 1..10) { delay(650); createProgress[id] = i / 10f }
            editComputer(id) { it.copy(status = Status.RUNNING) }
            createProgress.remove(id)
        }
        return id
    }

    fun restore(cid: String, commitId: String) {
        val c = commits[cid]?.firstOrNull { it.id == commitId } ?: return
        val undo = Commit(nextId("r"), "Today", nowLabel, "you", "Restore “${c.msg}”", null, c.files.map { FileChange("M", it.path, it.del, it.add) })
        commits[cid] = listOf(undo) + (commits[cid] ?: emptyList())
    }

    fun diff(path: String, add: Int, del: Int) = diffs[path] ?: DiffLine.generic(path, add, del)

    // MARK: terminal

    fun runTerminal(cid: String, folder: String?, line: String) {
        if (!capabilities.terminal) return
        val host = computer(cid)?.name?.lowercase()?.replace(" ", "-") ?: "pc"
        val out = mutableListOf("$host ${folder ?: "~"} $ $line")
        val kids = folder?.let { node(cid, it.split("/"))?.kids } ?: rootFolders(cid)
        val parts = line.trim().split(" ").filter { it.isNotEmpty() }
        when (parts.firstOrNull() ?: "") {
            "" -> {}
            "ls" -> out += kids.joinToString("  ") { if (it.isFolder) "${it.n}/" else it.n }
            "pwd" -> out += "/" + (folder ?: "home")
            "whoami" -> out += userName.lowercase()
            "date" -> out += Date().toString()
            "echo" -> out += parts.drop(1).joinToString(" ")
            "git" -> out += if (parts.getOrNull(1) == "log") (commits[cid] ?: emptyList()).take(5).map { "${it.id}  ${it.msg}" }
                            else listOf("On branch main", "nothing to commit, working tree clean")
            "clear" -> { terminal[cid] = emptyList(); return }
            "help" -> out += "ls  pwd  cd  echo  git status  git log  date  whoami  clear"
            else -> out += "${parts[0]}: command not found"
        }
        terminal[cid] = (terminal[cid] ?: emptyList()) + out
    }

    // MARK: account

    fun syncPush(token: String? = null) {
        if (token != null) pushToken = token
        prefs?.edit()?.putBoolean("finished", notifyFinish)?.putBoolean("approvals", notifyNeedsMe)?.apply()
        sync()
        val current = pushToken ?: return
        val service = core ?: return
        if (!signedIn || signingOut) return
        val revision = ++pushRevision
        val allowed = Notifications.allowed(ctx)
        val approvals = allowed && notifyNeedsMe
        val finished = allowed && notifyFinish
        scope.launch {
            if (revision != pushRevision) return@launch
            val registered = service.updatePush("fcm", current, approvals, finished)
            if (revision == pushRevision) pushReady = registered && (approvals || finished)
        }
    }

    fun signOut() {
        val service = core
        if (service == null) { signedIn = false; stack.clear(); return }
        if (signingOut) return
        signingOut = true
        pushReady = false
        val revision = ++pushRevision
        val token = pushToken
        if (token == null) { service.signOut(); return }
        scope.launch {
            if (revision != pushRevision) return@launch
            try { withTimeoutOrNull(1500) { service.updatePush("fcm", token, false, false) } }
            finally { if (revision == pushRevision) service.signOut() }
        }
    }
    fun signIn() { val c = core; if (c == null) signedIn = isSample else c.signIn() }
    /** The sign-in page was left before it finished. */
    fun cancelSignIn() { signInUrl = null; core?.cancelSignIn() }

    /** Live Updates and approval notifications follow the chats. */
    fun sync() = Notifications.sync(ctx, this)
}
