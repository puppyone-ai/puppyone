package ai.puppyone.mobile.ui

import ai.puppyone.mobile.model.Agent
import ai.puppyone.mobile.model.Store
import androidx.compose.ui.unit.dp
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import uniffi.po_mobile.ServerAgent
import uniffi.po_mobile.ServerAgentState
import uniffi.po_mobile.ServerAgentCatalog
import uniffi.po_mobile.ServerAgentChoice

internal class ServerPicker {
    var rows by mutableStateOf(emptyList<ServerAgent>())
    var needsAuth by mutableStateOf(emptyList<String>())
    var showStatus by mutableStateOf(false)
    var refresh by mutableStateOf(0)
    var message by mutableStateOf<String?>("Checking Agents…")
    private var allowDefault = true
    var choice by mutableStateOf<ServerAgentChoice?>(null)
        private set
    val selected get() = rows.firstOrNull { it.id == choice?.provider && it.state == ServerAgentState.READY }
    val label get() = selected?.label ?: "Choose an Agent"

    fun choose(agent: ServerAgent, modelId: String?, level: String?) {
        choice = ServerAgentChoice(agent.id, modelId, level, choice?.takeIf { it.provider == agent.id }?.mode)
        message = null
    }

    fun setMode(mode: String?) { choice = choice?.copy(mode = mode) }

    fun apply(catalog: ServerAgentCatalog) {
        val all = catalog.rows()
        rows = all.filter { it.state == ServerAgentState.READY }
        needsAuth = all.filter { it.state == ServerAgentState.SIGN_IN_REQUIRED }.map { it.label }
        showStatus = false
        if (choice != null) allowDefault = false
        choice = catalog.selection(choice, allowDefault)
        message = when {
            rows.isEmpty() -> "No Agents available here."
            choice == null && !allowDefault -> "Choose an available Agent again."
            else -> null
        }
    }
}

@Composable
internal fun ObserveServerAgents(store: Store, place: Pair<String, String?>?, picker: ServerPicker) {
    val cid = place?.first ?: return
    val folder = place.second
    val enabled = store.computer(cid)?.canSend(folder) == true
    LaunchedEffect(picker, enabled, picker.refresh) {
        picker.needsAuth = emptyList()
        picker.showStatus = false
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
internal fun ServerAgentItems(picker: ServerPicker, dismiss: () -> Unit) {
    var expanded by remember(picker, picker.rows) { mutableStateOf<String?>(null) }
    picker.message?.let { DropdownMenuItem({ Text(it) }, {}, enabled = false) }
    picker.rows.forEach { agent ->
        val mark = Agent.mark(agent.id, agent.iconKey)
        val open = expanded == agent.id
        DropdownMenuItem({ Text(agent.label) }, {
            if (agent.models.isEmpty()) {
                picker.choose(agent, null, null)
                dismiss()
            } else expanded = if (open) null else agent.id
        }, leadingIcon = { AgentMark(mark, 20.dp) }, trailingIcon = {
            if (agent.models.isNotEmpty()) Text(if (open) "−" else "+")
        })
        if (open) agent.models.forEach { model ->
            val levels: List<String?> = model.efforts.ifEmpty { listOf(null) }
            levels.forEach { level ->
                DropdownMenuItem({ Text(listOfNotNull(model.label, level).joinToString(" · ")) }, {
                    picker.choose(agent, model.id, level)
                    dismiss()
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
    if (picker.needsAuth.isNotEmpty()) {
        DropdownMenuItem({ Text("Agent status") }, { picker.showStatus = !picker.showStatus })
        if (picker.showStatus) {
            DropdownMenuItem({ Text("The computer reports that these CLIs need sign-in: ${picker.needsAuth.joinToString()}") }, {}, enabled = false)
        }
    }
    DropdownMenuItem({ Text("Refresh Agents") }, { picker.refresh++; dismiss() })
}
