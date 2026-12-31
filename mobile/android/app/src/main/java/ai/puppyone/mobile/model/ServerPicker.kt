package ai.puppyone.mobile.model

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import uniffi.po_mobile.MachineTarget
import uniffi.po_mobile.ServerAgent
import uniffi.po_mobile.ServerAgentChoice
import uniffi.po_mobile.ServerAgentFeed
import uniffi.po_mobile.ServerAgentState
import uniffi.po_mobile.ServerDraft
import uniffi.po_mobile.StarterPreference

internal data class AgentLocation(
    val target: MachineTarget, val registration: String?, val folder: String, val admission: String,
)

internal fun Computer.agentLocation(folder: String?): AgentLocation? {
    if (!personal || target == null || folder == null || !canSend(folder)) return null
    return AgentLocation(target, registration, folder, agentAdmissions[folder] ?: return null)
}

internal data class AgentUpdate(val rows: List<ServerAgent>, val draft: ServerDraft)

/** Read the choice only when a catalog arrives. An open menu may have
 * changed it while the worker waited for a sign-in check. */
internal interface AgentUpdates : AutoCloseable {
    suspend fun next(selection: () -> ServerDraft): AgentUpdate?
}

internal class NativeAgentUpdates(private val feed: ServerAgentFeed) : AgentUpdates {
    override suspend fun next(selection: () -> ServerDraft): AgentUpdate? =
        feed.nextAgents()?.use { catalog ->
            AgentUpdate(catalog.rows(), catalog.reconcile(selection(), StarterPreference.SOLE_PROVIDER))
        }

    override fun close() {
        feed.use { it.stopFollowing() }
    }
}

internal class ServerPicker(
    private val scope: CoroutineScope,
    private val current: () -> Boolean,
    private val open: (refresh: Boolean) -> AgentUpdates,
) {
    var rows by mutableStateOf(emptyList<ServerAgent>())
        private set
    var needsAuth by mutableStateOf(emptyList<String>())
        private set
    var showStatus by mutableStateOf(false)
    var message by mutableStateOf<String?>("Checking Agents…")
        private set
    private var draft by mutableStateOf(ServerDraft(null, false))
    private var worker: Job? = null
    private var feed: AgentUpdates? = null
    val selected get() = rows.firstOrNull { it.id == draft.choice?.provider }
    val choice get() = draft.choice?.takeIf { selected != null && current() }
    val label get() = selected?.label ?: "Choose an Agent"

    fun choose(agent: ServerAgent, modelId: String?, level: String?) {
        if (!current() || agent !in rows) return
        val next = ServerAgentChoice(agent.id, modelId, level, choice?.takeIf { it.provider == agent.id }?.mode)
        draft = ServerDraft(next, false)
        message = null
    }

    fun setMode(mode: String?) {
        val previous = choice ?: return
        if (mode == null || mode in selected?.modes.orEmpty()) draft = ServerDraft(previous.copy(mode = mode), false)
    }

    fun start(refresh: Boolean = false) {
        stop()
        if (!current()) {
            unavailable("Choose an authorized folder.")
            return
        }
        message = "Checking Agents…"
        worker = scope.launch {
            try {
                if (!current()) return@launch
                val source = open(refresh)
                feed = source
                try {
                    while (current()) {
                        val update = source.next { draft }
                        ensureActive()
                        if (!current()) return@launch
                        if (update == null) {
                            unavailable("Agent connection closed. Refresh the list.")
                            break
                        }
                        apply(update)
                    }
                } finally {
                    if (feed === source) release()
                }
            } catch (cancel: CancellationException) {
                throw cancel
            } catch (failure: Exception) {
                ensureActive()
                if (current()) unavailable(failure.message ?: "Couldn’t check Agents.")
            }
        }
    }

    private fun apply(update: AgentUpdate) {
        rows = update.rows.filter { it.state == ServerAgentState.READY }
        needsAuth = update.rows.filter { it.state == ServerAgentState.SIGN_IN_REQUIRED }.map { it.label }
        showStatus = false
        draft = update.draft
        message = when {
            rows.isEmpty() -> "No Agents available here."
            draft.needsSelection -> "Choose an available Agent again."
            else -> null
        }
    }

    private fun unavailable(reason: String) {
        rows = emptyList()
        needsAuth = emptyList()
        showStatus = false
        message = reason
    }

    private fun release() {
        val previous = feed
        feed = null
        previous?.close()
    }

    fun stop() {
        worker?.cancel()
        worker = null
        release()
    }
}
