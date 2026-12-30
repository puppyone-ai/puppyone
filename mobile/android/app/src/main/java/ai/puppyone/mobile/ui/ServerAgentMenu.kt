package ai.puppyone.mobile.ui

import ai.puppyone.mobile.model.Agent
import ai.puppyone.mobile.model.ServerPicker
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.unit.dp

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
    DropdownMenuItem({ Text("Refresh Agents") }, { picker.start(refresh = true); dismiss() })
}
