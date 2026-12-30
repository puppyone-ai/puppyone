package ai.puppyone.mobile.ui

import ai.puppyone.mobile.R
import ai.puppyone.mobile.model.Agent
import ai.puppyone.mobile.model.agentLocation
import ai.puppyone.mobile.model.Route
import ai.puppyone.mobile.model.Status
import ai.puppyone.mobile.model.Store
import ai.puppyone.mobile.model.agentKey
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
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.rememberCoroutineScope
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

/** A new chat: pick where it works (a computer's folder), pick the Agent (Hosted or Personal BYO CLI), say what to do. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NewChatScreen(store: Store, r: Route.NewChatR, initialAgentMenuOpen: Boolean = false) {
    val first = r.cid?.let { cid -> cid to (r.folder ?: store.computer(cid)?.defaultFolder()) }
        ?: (store.computers.firstOrNull { it.status.isUp && it.isCloud } ?: store.computers.firstOrNull())?.let { it.id to it.defaultFolder() }
    var place by remember { mutableStateOf(first) }
    var sendError by remember(place) { mutableStateOf<String?>(null) }
    var agent by remember { mutableStateOf(store.capabilities.defaultAgent) }
    var model by remember { mutableStateOf<String?>(null) }
    var effort by remember { mutableStateOf<String?>(null) }
    var text by remember { mutableStateOf(r.text) }
    var agentMenu by remember { mutableStateOf(false) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { if (r.text.isNotEmpty()) focus.requestFocus() }

    val selectedCid = place?.first
    val source = selectedCid?.let(store::computer)
    val personal = source?.personal == true
    val location = source?.agentLocation(place?.second)
    val scope = rememberCoroutineScope()
    val host = remember(store, location) { store.serverPicker(scope, location) }
    if (personal) DisposableEffect(host) {
        host.start()
        onDispose { host.stop() }
    }
    LaunchedEffect(selectedCid, source?.target, store.cloudAgents.connected) {
        if (!personal && store.cloudAgents.connected && selectedCid != null) {
            store.cloudAgents.probe(selectedCid)
            val info = store.cloudAgents.info(selectedCid)
            val sel = info?.selectedCli
            if (sel != null) {
                agent = Agent.of(agentKey(sel))
                val cli = info.clis.firstOrNull { it.id == sel }
                model = cli?.selectedModel
                effort = cli?.selectedEffort
            } else {
                agent = Agent.PUPPY
                model = null
                effort = null
            }
        }
    }

    val agentsInfo = selectedCid?.let(store.cloudAgents::info)
    var autoOpenedAgentMenu by remember { mutableStateOf(false) }
    LaunchedEffect(initialAgentMenuOpen, agentsInfo) {
        if (initialAgentMenuOpen && !autoOpenedAgentMenu && agentsInfo?.clis?.any { it.models.isNotEmpty() } == true) {
            autoOpenedAgentMenu = true
            agentMenu = true
        }
    }
    val selectedCliInfo = if (agent != Agent.PUPPY) agentsInfo?.clis?.firstOrNull { it.id == agent.key } else null
    val pickerLabel = if (personal) host.label else if (agent != Agent.PUPPY) {
        val m = model ?: selectedCliInfo?.selectedModel
        val display = selectedCliInfo?.models?.firstOrNull { it.id == m }?.label ?: m
        if (display != null) "${agent.label} · $display" else agent.label
    } else agent.label

    Column(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surface)) {
        TopAppBar(
            title = { Text("Where it works") },
            navigationIcon = { IconButton({ store.pop() }) { Sym(R.drawable.ms_close, tint = MaterialTheme.colorScheme.onSurface) } },
        )
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(bottom = 24.dp)) {
            store.computers.filter { it.status != Status.CREATING && (!it.personal || (it.status.isUp && it.folders.isNotEmpty())) }.forEach { c ->
                val off = c.status == Status.OFFLINE
                item(key = "h" + c.id) {
                    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(start = 16.dp, end = 24.dp, top = 12.dp, bottom = 4.dp),
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                        ComputerMark(c, 24.dp, store.isBusy(c.id), store.shapes)
                        Text(c.name, style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        val note = if (c.status == Status.ASLEEP && c.computeIssue == null) "Asleep · wakes when you send" else sideNote(c)
                        note?.let { Text(it, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                    }
                }
                if (c.folders.isEmpty()) {
                    item(key = c.id + "/home") {
                        val sel = place == (c.id to null)
                        val dim = if (off) 0.38f else 1f
                        Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).clickable { place = c.id to null }.padding(start = 16.dp, end = 12.dp),
                            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                            Sym(R.drawable.ms_folder_filled, tint = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = dim))
                            Text("Home folder", style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f), maxLines = 1,
                                color = MaterialTheme.colorScheme.onSurface.copy(alpha = dim))
                            RadioButton(sel, { place = c.id to null })
                        }
                    }
                } else {
                    items(c.folders, key = { c.id + "/" + it }) { f ->
                        val sel = place == (c.id to f)
                        val dim = if (off) 0.38f else 1f
                        Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).clickable { place = c.id to f }.padding(start = 16.dp, end = 12.dp),
                            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                            Sym(R.drawable.ms_folder_filled, tint = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = dim))
                            Text(c.folderLabels[f] ?: f, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f), maxLines = 1,
                                color = MaterialTheme.colorScheme.onSurface.copy(alpha = dim))
                            RadioButton(sel, { place = c.id to f })
                        }
                    }
                }
            }
        }
        // setup card + composer
        Column(Modifier.fillMaxWidth().background(Brush.verticalGradient(listOf(Color.Transparent, MaterialTheme.colorScheme.surface))).navigationBarsPadding().imePadding()) {
            sendError?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            if (!personal && store.cloudAgents.connected && selectedCid != null && agent != Agent.PUPPY) {
                agentsInfo?.status?.let { status ->
                    AgentSetupCard(store, selectedCid, status, Modifier.padding(horizontal = 12.dp, vertical = 4.dp))
                }
            }
            Surface(shape = RoundedCornerShape(28.dp), color = MaterialTheme.colorScheme.surfaceContainerHigh,
                modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp)) {
                Column(Modifier.padding(start = 8.dp, end = 8.dp, top = 14.dp, bottom = 8.dp)) {
                    Box(Modifier.padding(horizontal = 8.dp).fillMaxWidth()) {
                        if (text.isEmpty()) Text(if (personal && host.selected == null) "Choose an Agent…" else "Ask ${if (personal) host.label else agent.label}…", color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyLarge)
                        BasicTextField(text, { text = it }, textStyle = MaterialTheme.typography.bodyLarge.copy(color = MaterialTheme.colorScheme.onSurface),
                            cursorBrush = SolidColor(MaterialTheme.colorScheme.primary), maxLines = 6, modifier = Modifier.fillMaxWidth().focusRequester(focus))
                    }
                    Row(Modifier.padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        place?.let { (cid, f) ->
                            store.computer(cid)?.let { c ->
                                Row(Modifier.padding(start = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                    ComputerMark(c, 16.dp)
                                    Text(f?.let { c.folderLabels[it] ?: it } ?: c.name, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                                }
                            }
                        }
                        Spacer(Modifier.weight(1f))
                        Box {
                            Row(Modifier.clip(RoundedCornerShape(8.dp)).clickable { agentMenu = true }.padding(8.dp),
                                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                if (!personal) AgentMark(agent, 18.dp)
                                else host.selected?.let { AgentMark(Agent.mark(it.id, it.iconKey), 18.dp) }
                                Text(pickerLabel, style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                Sym(R.drawable.ms_arrow_drop_down, 20.dp)
                            }
                            DropdownMenu(agentMenu, { agentMenu = false }) {
                                if (personal) {
                                    ServerAgentItems(host) { agentMenu = false }
                                } else if (store.capabilities.localAgents.isNotEmpty()) {
                                    store.capabilities.localAgents.forEach { a ->
                                        if (a.models.size > 1) a.models.forEach { m ->
                                            DropdownMenuItem({ Text("${a.label} · $m") }, { agent = a; model = m; effort = null; agentMenu = false },
                                                leadingIcon = { AgentMark(a, 20.dp) },
                                                trailingIcon = { if (agent == a && (model ?: a.models.first()) == m) Sym(R.drawable.ms_check, 18.dp) })
                                        } else DropdownMenuItem({ Text(a.label) }, { agent = a; model = null; effort = null; agentMenu = false },
                                            leadingIcon = { AgentMark(a, 20.dp) }, trailingIcon = { if (agent == a) Sym(R.drawable.ms_check, 18.dp) })
                                    }
                                } else {
                                    DropdownMenuItem(
                                        text = { Text(Agent.PUPPY.label) },
                                        onClick = {
                                            agent = Agent.PUPPY; model = null; effort = null; agentMenu = false
                                            selectedCid?.let { store.cloudAgents.select(it, null) }
                                        },
                                        leadingIcon = { AgentMark(Agent.PUPPY, 20.dp) },
                                        trailingIcon = { if (agent == Agent.PUPPY) Sym(R.drawable.ms_check, 18.dp) },
                                    )
                                    val info = agentsInfo
                                    if (info != null && !info.unsupported) {
                                        HorizontalDivider()
                                        info.clis.forEach { cli ->
                                            val a = Agent.of(agentKey(cli.id))
                                            if (cli.loggedIn && cli.models.isNotEmpty()) {
                                                cli.models.forEach { m ->
                                                    val active = agent == a && (model ?: cli.selectedModel) == m.id
                                                    DropdownMenuItem(
                                                        text = { Text("${cli.label} · ${m.label}") },
                                                        onClick = {
                                                            agent = a; model = m.id; effort = m.defaultEffort; agentMenu = false
                                                            selectedCid?.let { store.cloudAgents.select(it, cli.id, m.id, m.defaultEffort) }
                                                        },
                                                        leadingIcon = { AgentMark(a, 20.dp) },
                                                        trailingIcon = { if (active) Sym(R.drawable.ms_check, 18.dp) },
                                                    )
                                                }
                                            } else {
                                                DropdownMenuItem(
                                                    text = { Text(cli.label) },
                                                    onClick = {
                                                        agent = a; model = cli.selectedModel; effort = cli.selectedEffort; agentMenu = false
                                                        selectedCid?.let { store.cloudAgents.select(it, cli.id, cli.selectedModel, cli.selectedEffort) }
                                                    },
                                                    leadingIcon = { AgentMark(a, 20.dp) },
                                                    trailingIcon = { if (agent == a) Sym(R.drawable.ms_check, 18.dp) },
                                                )
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        Spacer(Modifier.width(4.dp))
                        val byoBlocked = if (personal) host.selected == null else store.cloudAgents.connected && agent != Agent.PUPPY && selectedCliInfo?.loggedIn != true
                        val can = place?.let { (cid, f) -> store.computer(cid)?.canSend(f) } == true && !byoBlocked && text.isNotBlank()
                        FilledIconButton({
                            val (_, f) = place ?: return@FilledIconButton
                            if (personal && host.choice == null) return@FilledIconButton
                            val id = store.newChat(
                                source ?: return@FilledIconButton,
                                f,
                                if (personal) Agent.of(host.selected?.id ?: return@FilledIconButton) else agent,
                                if (personal) host.choice?.model else model ?: selectedCliInfo?.selectedModel,
                                text.trim(),
                                if (personal) host.choice?.effort else effort ?: selectedCliInfo?.selectedEffort,
                                if (personal) host.choice?.mode else null,
                            )
                            if (id == null) {
                                sendError = "Couldn’t send. Your message is still here."
                                return@FilledIconButton
                            }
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
