package ai.puppyone.mobile.model

import ai.puppyone.mobile.Notifications
import ai.puppyone.mobile.screen.WorkspaceScreens
import uniffi.po_mobile.AccountInfo
import uniffi.po_mobile.AccountState
import uniffi.po_mobile.Change
import uniffi.po_mobile.ComputerKind
import uniffi.po_mobile.CreationOptions
import uniffi.po_mobile.LoadState
import uniffi.po_mobile.MachineTarget
import uniffi.po_mobile.Mobile
import uniffi.po_mobile.PersonalIssue
import uniffi.po_mobile.SpaceInfo
import uniffi.po_mobile.accountTransition
import uniffi.po_mobile.creationOptions
import uniffi.po_mobile.debugDemoAgents
import uniffi.po_mobile.followPersonalHistory
import android.annotation.SuppressLint
import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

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
 * Composition root and route owner. A real store binds account-scoped
 * services. Only sample() supplies bundled content and scripted actions.
 */
@SuppressLint("StaticFieldLeak")
class Store private constructor(private val ctx: Context, private val data: SampleData? = null) {
    companion object {
        @Volatile private var instance: Store? = null
        fun get(ctx: Context): Store = instance ?: synchronized(this) { instance ?: Store(ctx.applicationContext).also { instance = it; it.start() } }
        /** Previews and tests. */
        fun sample(ctx: Context): Store = Store(ctx.applicationContext, SampleData.load(ctx)).also { it.start() }
        /**
         * Debug-only isolated store driven by Rust bridge's scripted `MobileAgents`
         * demo (`--es byo_demo <menu|waking|needs>`), never touching the
         * signed-in account or real cloud computers.
         */
        fun byoDemo(ctx: Context, mode: String): Store =
            Store(ctx.applicationContext).also { it.startByoDemo(mode) }
    }

    private val scope = MainScope()
    private val directory = WorkspaceDirectory(data?.computers.orEmpty(), data?.chats.orEmpty())

    /** The core; `null` when this store runs on the sample data (or the build has no account service). */
    private var backend: Backend = if (data != null) Backend.Sample else Backend.CoreBackend(null)
    private val core: Mobile? get() = (backend as? Backend.CoreBackend)?.client
    val capabilities get() = backend.capabilities
    private val prefs = if (data != null) null else ctx.getSharedPreferences("mobile-preferences", Context.MODE_PRIVATE)
    private val delivery = PushDelivery(
        scope,
        update = { token, approvals, finished -> core?.updatePush("fcm", token, approvals, finished) == true },
        changed = ::sync,
    )
    val pushReady get() = delivery.ready
    private val signingOut get() = delivery.signingOut
    internal val history = ServerHistory()
    fun replyDraft(id: String): ReplyDraft = directory.draft(id)
    private var login: String? = null
    var account by mutableStateOf<AccountInfo?>(null)
        private set
    /** The sign-in page to show while the core waits for its callback. */
    var signInUrl by mutableStateOf<String?>(null)
    private val personal = PersonalDirectory()
    var personalIssue by mutableStateOf<PersonalIssue?>(null)
    val loadingSessions = mutableStateMapOf<String, Boolean>()
    var loadState by mutableStateOf<LoadState>(LoadState.Idle)
    val spaces = mutableStateListOf<SpaceInfo>()
    var startError by mutableStateOf<String?>(null)
    internal val deviceAccess = DeviceAccess(scope) {
        check(signedIn && !signingOut)
        checkNotNull(backend as? Backend.CoreBackend).accessDevices()
    }
    internal val files = WorkspaceFiles(::activeClient, personal, ::computer)
    internal val screens = WorkspaceScreens(::computer, ::activeClient, capabilities.previewScreen)
    internal val cloudAgents = CloudAgents { id -> computer(id)?.takeIf { signedIn && !signingOut } }

    var signedIn by mutableStateOf(data != null)
        private set
    var userName by mutableStateOf(data?.userName.orEmpty())
    var userEmail by mutableStateOf(data?.userEmail.orEmpty())
    val plan = data?.plan
    internal val catalog by lazy { data?.let(ShapeCatalog::preview) ?: ShapeCatalog.live() }
    val shapes get() = catalog.shapes
    val shapeOrder get() = catalog.order
    val quietColors get() = catalog.colors

    val computers: List<Computer> get() = directory.computers
    val chats: List<Chat> get() = directory.chats
    private val preview = data?.let { SampleWorkspace(scope, directory, it, ::sync, ::finished) }
    private val live = if (preview != null) null else LiveChats(
        scope, directory, NativeChatConnector(::activeClient, personal), cloudAgents,
        active = { activeClient() != null }, sync = ::sync, finished = ::finished,
    )
    private val commands: ChatCommands = preview?.messages ?: checkNotNull(live)
    val commits get() = preview?.commits.orEmpty()
    val changes = data?.changes.orEmpty()
    val bodies = data?.bodies.orEmpty()
    val terminal get() = preview?.terminal.orEmpty()
    val createProgress get() = preview?.createProgress.orEmpty()

    private fun activeClient() = core?.takeIf { signedIn && !signingOut }
    private fun finished(chat: Chat) {
        if (!signedIn || signingOut) return
        Notifications.finished(ctx, this, chat)
        computer(chat.c)?.takeIf { it.isCloud }?.target?.let { activeClient()?.loadSessions(it) }
    }

    private fun start() {
        if (preview != null) {
            preview.messages.start()
            return
        }
        backend = Backend.CoreBackend(Core.start(ctx, CoreEvents(::apply)))
        if (core == null) startError = "This build has no account service."
        // The broker may have finished restoring before CoreEvents was attached.
        apply(Change.Account)
    }

    private fun startByoDemo(mode: String) {
        val cid = "demo-studio"
        signedIn = true
        userName = "Demo"
        userEmail = "demo@puppyone.local"
        directory.computers.add(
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
                target = MachineTarget(cid, ComputerKind.CLOUD, cid),
            ),
        )
        cloudAgents.connect { refresh ->
            debugDemoAgents(mode, cid, AgentsListener(refresh))
        }
        cloudAgents.refresh(cid)
    }

    // MARK: the core's changes

    private fun apply(change: Change) {
        val core = core ?: return
        when (change) {
            is Change.Account -> applyAccount(core)
            is Change.OpenUrl -> if (core.account().state == AccountState.SIGNING_IN) signInUrl = change.url
            is Change.CloseBrowser -> if (core.account().state != AccountState.SIGNING_IN) signInUrl = null
            is Change.Computers -> {
                if (activeClient() == null) return
                val state = core.loadState()
                val organizations = core.spaces()
                val snapshot = core.machineSnapshot()
                if (login != core.account().login) return
                loadState = state
                spaces.clear()
                spaces.addAll(organizations)
                val known = computers.associate { it.id to it.target }
                personalIssue = snapshot.personalIssue
                val next = snapshot.cloud.map { Computer.of(it) } + personal.apply(snapshot.personal)
                val incoming = next.associateBy { it.id }
                for (old in computers) reconcileComputer(old, incoming[old.id])
                directory.computers.clear()
                directory.computers.addAll(next)
                loadingSessions.keys.retainAll(incoming.keys)
                snapshot.cloud.map { it.target }.filter { it != known[it.id] }.forEach { core.loadSessions(it) }
            }
            is Change.SessionLoading -> {
                val id = change.computerId
                if (activeClient() != null && computer(id) != null && core.sessionsLoading(id)) loadingSessions[id] = true
                else loadingSessions.remove(id)
            }
            is Change.Sessions -> applySessions(core, change.computerId)
            is Change.Files -> if (activeClient() != null) files.changed(change.computerId)
        }
    }

    private fun reconcileComputer(old: Computer, incoming: Computer?) {
        val current = incoming?.takeIf { it.target == old.target && it.registration == old.registration }
        val cid = old.id
        if (old.personal && old.historyLocations != current?.historyLocations) history.stop(cid)
        if (current == null || old.personal && (!current.status.isUp || current.paused)) {
            screens.revoke(cid)
        }
        if (current == null) {
            folded.remove(cid)
            cloudAgents.remove(cid)
            computerTab.remove(cid)
            loadingSessions.remove(cid)
        }
        val expiredReads = old.readAdmissions.keys.filter { old.readAdmissions[it] != current?.readAdmissions?.get(it) }
        val expiredAgents = old.agentAdmissions.keys.filter { old.agentAdmissions[it] != current?.agentAdmissions?.get(it) }
        val lost = (old.folders.toSet() - current?.folders.orEmpty().toSet()) + expiredAgents
        val paths = (old.folderLabels.keys - current?.folderLabels.orEmpty().keys) + expiredReads
        if (current != null && lost.isEmpty() && paths.isEmpty()) return
        if (current == null || paths.isNotEmpty()) files.remove(old)
        val removed = chats.filter { it.c == cid && (current == null || it.f in lost) }.map { it.id }.toSet()
        retire(removed)
        stack.removeAll { route ->
            when (route) {
                is Route.ComputerR -> route.cid == cid && current == null
                is Route.FolderR -> route.cid == cid && (current == null || route.path.firstOrNull() in paths)
                is Route.FileR -> route.cid == cid && (current == null || route.path.firstOrNull() in paths)
                is Route.NewChatR -> route.cid == cid && (current == null || route.folder in lost)
                is Route.CommitR -> route.cid == cid && current == null
                is Route.DiffR -> route.cid == cid && current == null
                is Route.TerminalR -> route.cid == cid && (current == null || route.folder in paths)
                else -> false
            }
        }
    }

    private fun retire(ids: Set<String>) {
        if (ids.isEmpty()) return
        commands.retire(ids)
        directory.retire(ids)
        stack.removeAll { it is Route.ChatR && it.id in ids }
    }

    private fun applyAccount(core: Mobile) {
        val current = core.account()
        val next = accountTransition(login, current)
        val wasIn = signedIn
        login = next.login
        account = current
        if (next.reset) {
            signedIn = false
            clearAccount()
        } else if (wasIn && !next.signedIn && !signingOut) {
            pauseAccount()
            delivery.reset()
        }
        signedIn = next.signedIn
        if (!signedIn || signingOut) return
        current.email?.let { email ->
            userEmail = email
            userName = email.substringBefore('@').replaceFirstChar { it.uppercase() }
        }
        if (!wasIn || next.reset) {
            cloudAgents.connect { refresh -> core.agents(AgentsListener(refresh)) }
            // The directories may have finished loading before the login callback.
            apply(Change.Computers)
            syncPush()
        }
    }

    private fun pauseAccount() {
        history.stop()
        cloudAgents.clear()
        live?.clear()
        deviceAccess.reset()
        screens.clear()
    }

    private fun clearAccount() {
        pauseAccount()
        delivery.reset()
        directory.clear()
        signInUrl = null
        userName = ""
        userEmail = ""
        screenExpanded = false
        computerTab.clear()
        personal.apply(emptyList())
        personalIssue = null
        loadingSessions.clear()
        stack.clear()
        folded.clear()
        spaces.clear()
        files.clear()
        loadState = LoadState.Idle
        Notifications.clear(ctx)
    }

    private fun applySessions(core: Mobile, cid: String) {
        val c = computer(cid)?.takeIf { signedIn && !signingOut && it.isCloud } ?: return
        val page = core.sessionPage(c.target ?: return) ?: return
        applyPage(c, ChatPage(page.rows, page.status))
    }

    private fun applyPage(c: Computer, page: ChatPage) {
        retire(directory.merge(c, page, live?.openIds.orEmpty()))
    }

    internal fun serverPicker(scope: CoroutineScope, place: AgentLocation?) = ServerPicker(
        scope = scope,
        current = {
            signedIn && !signingOut && place != null &&
                computer(place.target.id)?.agentLocation(place.folder) == place
        },
        open = { refresh ->
            val source = requireNotNull(place)
            val folder = personal.grant(source.target, source.folder, source.admission, agent = true)
            NativeAgentUpdates(folder.agentFeed(refresh))
        },
    )

    internal suspend fun followChatHistory(id: String, locations: List<AgentLocation>) {
        history.follow(
            id, locations,
            current = { signedIn && !signingOut && computer(id)?.historyLocations == locations },
            open = {
                val handles = locations.map { personal.grant(it.target, it.folder, it.admission, agent = true) }
                NativeHistoryUpdates(followPersonalHistory(handles))
            },
        ) { folder, page ->
            computer(id)?.let { applyPage(it, ChatPage.personal(folder, page)) }
        }
    }

    /** Signed in with the computers loaded (sample: always). */
    val askForNotifications get() = preview != null || (signedIn && !signingOut && account?.state == AccountState.SIGNED_IN && loadState == LoadState.Ready)

    /** Pull to refresh: the computers, then each one's sessions. */
    fun reload() {
        val core = activeClient() ?: return
        core.refresh()
        live?.reload()
        computers.filter { it.isCloud }.mapNotNull { it.target }.forEach { core.loadSessions(it) }
    }

    fun openChat(id: String) { live?.open(id) }
    fun closeChat(id: String) { live?.close(id) }

    val stack = mutableStateListOf<Route>()
    val folded = mutableStateListOf<String>().apply { addAll(preview?.initiallyFolded.orEmpty()) }
    var appearance by mutableStateOf(Appearance.SYSTEM)
    var notifyFinish by mutableStateOf(prefs?.getBoolean("finished", true) ?: true)
    var notifyNeedsMe by mutableStateOf(prefs?.getBoolean("approvals", true) ?: true)
    var notifySleepWake by mutableStateOf(false)
    var screenExpanded by mutableStateOf(false)
    val computerTab = mutableStateMapOf<String, ComputerTab>()
    private var monitor: kotlinx.coroutines.Job? = null
    var foreground = true
        set(value) {
            field = value
            monitor?.cancel()
            if (value && capabilities.remoteContent) monitor = scope.launch {
                while (true) {
                    delay(30_000)
                    if (signedIn && !signingOut) core?.refreshPersonal()
                }
            }
        }

    // MARK: lookups

    fun computer(id: String) = directory.computer(id)
    fun chat(id: String) = directory.chat(id)
    fun chatsOn(cid: String) = chats.filter { it.c == cid && !it.historyOnly }
    fun isBusy(cid: String) = chats.any { it.c == cid && it.st == ChatState.WORKING }
    fun node(cid: String, path: List<String>) = preview?.node(cid, path)
    fun rootFolders(cid: String) = preview?.rootFolders(cid).orEmpty()

    /** The chat whose cloud computer's screen hangs around the camera (the chat on top of the stack). */
    val screenChat: Chat?
        get() {
            val r = stack.lastOrNull() as? Route.ChatR ?: return null
            val ch = chat(r.id) ?: return null
            val c = computer(ch.c) ?: return null
            return if ((capabilities.liveScreen || capabilities.previewScreen) && c.isCloud && c.status != Status.CREATING) ch else null
        }

    fun push(r: Route) {
        if (r is Route.TerminalR && !capabilities.terminal) return
        if (r is Route.NewComputer && !capabilities.provisioning) return
        if (r is Route.UseOwnComputer && !capabilities.ownComputerSetup) return
        if (r is Route.DiffR && !capabilities.localContent) return
        if ((r is Route.FileR || r is Route.FolderR || r is Route.CommitR) &&
            !capabilities.localContent && !capabilities.remoteContent) return
        stack.add(r)
    }
    fun pop() { if (stack.isNotEmpty()) stack.removeAt(stack.lastIndex) }

    fun newChat(
        source: Computer, folder: String?, agent: Agent, model: String?, text: String,
        effort: String? = null, mode: String? = null,
    ): String? {
        if (!signedIn || signingOut) return null
        return directory.newChat(source, folder, agent, model, text, effort, mode, commands)
    }

    fun send(chatId: String, text: String, attachments: List<String> = emptyList()) =
        signedIn && !signingOut && commands.send(chatId, text, attachments)

    fun retryRefused(chatId: String, requestId: String) { live?.retryRefused(chatId, requestId) }
    fun stop(chatId: String) = commands.stop(chatId)
    fun decide(chatId: String, d: Decision, requestId: String? = null) = commands.decide(chatId, d, requestId)
    fun setAgent(id: String, agent: Agent, model: String?, effort: String? = null) =
        commands.setAgent(id, agent, model, effort)

    fun renameChat(id: String, name: String) {
        if (capabilities.chatEditing && name.isNotBlank()) directory.edit(id) { it.copy(t = name) }
    }

    fun deleteChat(id: String) {
        if (!capabilities.chatEditing) return
        retire(setOf(id))
        sync()
    }

    fun wake(cid: String) { preview?.wake(cid) }
    fun sleep(cid: String) { preview?.sleep(cid) }
    fun restart(cid: String) { preview?.restart(cid) }
    fun renameComputer(cid: String, name: String) { preview?.renameComputer(cid, name) }
    fun setLook(cid: String, shape: String, color: String) { preview?.setLook(cid, shape, color) }
    fun setSleepAfter(cid: String, value: String) { preview?.setSleepAfter(cid, value) }

    fun deleteComputer(cid: String) {
        val workspace = preview ?: return
        val old = computer(cid) ?: return
        reconcileComputer(old, null)
        workspace.remove(cid)
        sync()
    }

    internal fun destinations(selected: String?): CreationOptions =
        if (capabilities.requiresOrganization) creationOptions(spaces.toList(), selected)
        else CreationOptions(emptyList(), null)

    fun provision(route: Route.NewComputer, name: String, shape: String, color: String, size: String, region: String) {
        val service = backend
        val organization = destinations(route.form.selected).selected?.id
        fun current() = stack.lastOrNull() === route && signedIn && !signingOut && service === backend &&
            capabilities.provisioning && (!capabilities.requiresOrganization ||
                organization != null && destinations(route.form.selected).selected?.id == organization)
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

    internal fun createComputer(name: String, shape: String, color: String, size: String, region: String) =
        checkNotNull(preview).createComputer(name, shape, color, size, region)

    fun restore(cid: String, commitId: String) { preview?.restore(cid, commitId) }
    fun diff(path: String, add: Int, del: Int) = preview?.diff(path, add, del).orEmpty()
    fun runTerminal(cid: String, folder: String?, line: String) { preview?.runTerminal(cid, folder, line) }

    // MARK: account

    fun syncPush(token: String? = null) {
        prefs?.edit()?.putBoolean("finished", notifyFinish)?.putBoolean("approvals", notifyNeedsMe)?.apply()
        sync()
        if (!capabilities.push) return
        val allowed = Notifications.allowed(ctx)
        delivery.sync(token, signedIn, allowed && notifyNeedsMe, allowed && notifyFinish)
    }

    fun signOut() {
        if (signingOut) return
        pauseAccount()
        val service = core
        if (service == null) {
            signedIn = false
            stack.clear()
            return
        }
        delivery.signOut(service::signOut)
    }

    fun signIn() { val c = core; if (c == null) signedIn = preview != null else c.signIn() }
    /** The sign-in page was left before it finished. */
    fun cancelSignIn() { signInUrl = null; core?.cancelSignIn() }

    /** Live Updates and approval notifications follow the chats. */
    fun sync() = Notifications.sync(ctx, this)
}
