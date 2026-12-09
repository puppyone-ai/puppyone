package ai.puppyone.mobile.ui

import ai.puppyone.mobile.R
import ai.puppyone.mobile.model.Agent
import ai.puppyone.mobile.model.Route
import ai.puppyone.mobile.model.Status
import ai.puppyone.mobile.model.Store
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/** A new chat: pick where it works (a computer's folder), pick the Agent, say what to do. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NewChatScreen(store: Store, r: Route.NewChatR) {
    val first = r.cid?.let { cid -> cid to (r.folder ?: store.computer(cid)?.folders?.firstOrNull()) }
        ?: store.computers.firstOrNull { it.status.isUp && it.isCloud }?.let { it.id to it.folders.firstOrNull() }
    var place by remember { mutableStateOf(first) }
    var agent by remember { mutableStateOf(store.agents(null).let { if (Agent.CODEX in it) Agent.CODEX else it.first() }) }
    var model by remember { mutableStateOf<String?>(null) }
    var text by remember { mutableStateOf(r.text) }
    var agentMenu by remember { mutableStateOf(false) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { if (r.text.isNotEmpty()) focus.requestFocus() }

    Column(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surface)) {
        TopAppBar(
            title = { Text("Where it works") },
            navigationIcon = { IconButton({ store.pop() }) { Sym(R.drawable.ms_close, tint = MaterialTheme.colorScheme.onSurface) } },
        )
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(bottom = 24.dp)) {
            store.computers.filter { it.status != Status.CREATING }.forEach { c ->
                val off = c.status == Status.OFFLINE
                item(key = "h" + c.id) {
                    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(start = 16.dp, end = 24.dp, top = 12.dp, bottom = 4.dp),
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                        ComputerMark(c, 24.dp, store.isBusy(c.id), store.shapes)
                        Text(c.name, style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        val note = when (c.status) { Status.ASLEEP -> "Asleep · wakes when you send"; Status.OFFLINE -> "Offline"; else -> null }
                        note?.let { Text(it, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                    }
                }
                items(c.folders, key = { c.id + "/" + it }) { f ->
                    val sel = place == (c.id to f)
                    val dim = if (off) 0.38f else 1f
                    Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).clickable { place = c.id to f }.padding(start = 16.dp, end = 12.dp),
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                        Sym(R.drawable.ms_folder_filled, tint = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = dim))
                        Text(f, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f), maxLines = 1,
                            color = MaterialTheme.colorScheme.onSurface.copy(alpha = dim))
                        RadioButton(sel, { place = c.id to f })
                    }
                }
            }
        }
        // the composer
        Box(Modifier.fillMaxWidth().background(Brush.verticalGradient(listOf(Color.Transparent, MaterialTheme.colorScheme.surface))).navigationBarsPadding().imePadding()) {
            Surface(shape = RoundedCornerShape(28.dp), color = MaterialTheme.colorScheme.surfaceContainerHigh,
                modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp)) {
                Column(Modifier.padding(start = 8.dp, end = 8.dp, top = 14.dp, bottom = 8.dp)) {
                    Box(Modifier.padding(horizontal = 8.dp).fillMaxWidth()) {
                        if (text.isEmpty()) Text("Ask ${agent.label}…", color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyLarge)
                        BasicTextField(text, { text = it }, textStyle = MaterialTheme.typography.bodyLarge.copy(color = MaterialTheme.colorScheme.onSurface),
                            cursorBrush = SolidColor(MaterialTheme.colorScheme.primary), maxLines = 6, modifier = Modifier.fillMaxWidth().focusRequester(focus))
                    }
                    Row(Modifier.padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        place?.let { (cid, f) ->
                            store.computer(cid)?.let { c ->
                                Row(Modifier.padding(start = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                    ComputerMark(c, 16.dp)
                                    Text(f ?: c.name, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                                }
                            }
                        }
                        Spacer(Modifier.weight(1f))
                        Box {
                            Row(Modifier.clip(RoundedCornerShape(8.dp)).clickable { agentMenu = true }.padding(8.dp),
                                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                AgentMark(agent, 18.dp)
                                Text(agent.label, style = MaterialTheme.typography.labelLarge)
                                Sym(R.drawable.ms_arrow_drop_down, 20.dp)
                            }
                            DropdownMenu(agentMenu, { agentMenu = false }) {
                                store.agents(place?.first).forEach { a ->
                                    if (a.models.size > 1) a.models.forEach { m ->
                                        DropdownMenuItem({ Text("${a.label} · $m") }, { agent = a; model = m; agentMenu = false },
                                            leadingIcon = { AgentMark(a, 20.dp) },
                                            trailingIcon = { if (agent == a && (model ?: a.models.first()) == m) Sym(R.drawable.ms_check, 18.dp) })
                                    } else DropdownMenuItem({ Text(a.label) }, { agent = a; model = null; agentMenu = false },
                                        leadingIcon = { AgentMark(a, 20.dp) }, trailingIcon = { if (agent == a) Sym(R.drawable.ms_check, 18.dp) })
                                }
                            }
                        }
                        Spacer(Modifier.width(4.dp))
                        val can = place != null && text.isNotBlank()
                        FilledIconButton({
                            val (cid, f) = place ?: return@FilledIconButton
                            val id = store.newChat(cid, f, agent, model, text.trim())
                            store.pop()
                            store.push(Route.ChatR(id))
                        }, enabled = can) {
                            Sym(R.drawable.ms_arrow_upward, 20.dp, tint = if (can) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                }
            }
        }
    }
}
