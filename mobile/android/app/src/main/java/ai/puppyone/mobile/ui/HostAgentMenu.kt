package ai.puppyone.mobile.ui

import ai.puppyone.mobile.model.Store
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import uniffi.po_mobile.HostAgent
import uniffi.po_mobile.HostAgentState
import uniffi.po_mobile.HostAgentCatalog
import uniffi.po_mobile.HostAgentChoice

internal class HostPicker {
    var rows by mutableStateOf(emptyList<HostAgent>())
    var refresh by mutableStateOf(0)
    var message by mutableStateOf<String?>("Checking Agents…")
    private var allowDefault = true
    var choice by mutableStateOf<HostAgentChoice?>(null)
        private set
    val selected get() = rows.firstOrNull { it.id == choice?.provider && it.state == HostAgentState.READY }
    val label get() = selected?.label ?: "Choose an Agent"

    fun choose(agent: HostAgent, modelId: String?, level: String?) {
        choice = HostAgentChoice(agent.id, modelId, level, choice?.takeIf { it.provider == agent.id }?.mode)
        message = null
    }

    fun setMode(mode: String?) { choice = choice?.copy(mode = mode) }

    fun apply(catalog: HostAgentCatalog) {
        rows = catalog.rows()
        if (choice != null) allowDefault = false
        choice = catalog.selection(choice, allowDefault)
        message = when {
            rows.isEmpty() -> "No Agents reported by this computer."
            choice == null && !allowDefault -> "Choose an available Agent again."
            else -> null
        }
    }
}

@Composable
internal fun ObserveHostAgents(store: Store, place: Pair<String, String?>?, picker: HostPicker) {
    val cid = place?.first ?: return
    val folder = place.second
    val enabled = store.computer(cid)?.canSend(folder) == true
    LaunchedEffect(picker, enabled, picker.refresh) {
        if (!enabled || folder == null) {
            picker.rows = emptyList()
            picker.message = "Choose an authorized folder."
            return@LaunchedEffect
        }
        picker.message = "Checking Agents…"
        try {
            val feed = store.personal.grant(cid, folder, true).agentFeed(picker.refresh > 0)
            try {
                while (true) {
                    val next = feed.nextAgents() ?: break
                    currentCoroutineContext().ensureActive()
                    next.use { picker.apply(it) }
                }
            } finally { feed.stopFollowing() }
        } catch (cancel: CancellationException) { throw cancel }
        catch (error: Exception) {
            picker.rows = emptyList()
            picker.message = error.message ?: "Couldn’t check Agents."
        }
    }
}

@Composable
internal fun HostAgentItems(picker: HostPicker, dismiss: () -> Unit) {
    picker.message?.let { DropdownMenuItem({ Text(it) }, {}, enabled = false) }
    picker.rows.forEach { agent ->
        if (agent.state != HostAgentState.READY) {
            val status = when (agent.state) {
                HostAgentState.SIGN_IN_REQUIRED -> "Sign in on computer"
                HostAgentState.NOT_INSTALLED -> "Not installed"
                HostAgentState.DETECTED -> "Not verified"
                else -> "Unavailable"
            }
            DropdownMenuItem({ Text("${agent.label} · $status") }, {}, enabled = false)
        } else if (agent.models.isEmpty()) {
            DropdownMenuItem({ Text(agent.label) }, { picker.choose(agent, null, null); dismiss() })
        } else agent.models.forEach { model ->
            val levels: List<String?> = model.efforts.ifEmpty { listOf(null) }
            levels.forEach { level ->
                DropdownMenuItem({ Text(listOfNotNull(agent.label, model.label, level).joinToString(" · ")) }, {
                    picker.choose(agent, model.id, level); dismiss()
                })
            }
        }
    }
    picker.selected?.modes?.takeIf { it.isNotEmpty() }?.let { modes ->
        HorizontalDivider()
        DropdownMenuItem({ Text("Mode · Default") }, { picker.setMode(null); dismiss() })
        modes.forEach { mode ->
            DropdownMenuItem({ Text("Mode · $mode") }, { picker.setMode(mode); dismiss() })
        }
    }
    HorizontalDivider()
    DropdownMenuItem({ Text("Refresh Agents") }, { picker.refresh++; dismiss() })
}
