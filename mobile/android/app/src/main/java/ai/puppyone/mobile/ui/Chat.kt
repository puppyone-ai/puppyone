package ai.puppyone.mobile.ui

import ai.puppyone.mobile.R
import ai.puppyone.mobile.model.Agent
import ai.puppyone.mobile.model.agentKey
import ai.puppyone.mobile.model.Chat
import ai.puppyone.mobile.model.ChatState
import ai.puppyone.mobile.model.Computer
import ai.puppyone.mobile.model.Decision
import ai.puppyone.mobile.model.Route
import ai.puppyone.mobile.model.Status
import ai.puppyone.mobile.model.Step
import ai.puppyone.mobile.model.StepKind
import ai.puppyone.mobile.model.Store
import ai.puppyone.mobile.model.Turn
import ai.puppyone.mobile.model.clock
import ai.puppyone.mobile.model.fmtSeconds
import android.content.ClipData
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.statusBarsIgnoringVisibility
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.RadioButton
import androidx.compose.material3.SecondaryTabRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch

@OptIn(ExperimentalMaterial3Api::class, androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
fun ChatScreen(store: Store, id: String) {
    // Followed through the core while on screen (a working chat keeps being followed).
    DisposableEffect(id) {
        store.openChat(id)
        onDispose { store.closeChat(id) }
    }
    val ch = store.chat(id) ?: return
    val c = store.computer(ch.c) ?: return
    var menu by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf(false) }
    var agentSheet by remember { mutableStateOf(false) }
    var attachSheet by remember { mutableStateOf(false) }
    var timeline by remember { mutableStateOf<Turn?>(null) }
    var approvalDismissed by remember(ch.approvalId, ch.activityTurn?.ask?.cmd) { mutableStateOf(false) }
    var draft by rememberSaveable(id) { mutableStateOf("") }
    val attachments = remember(id) { mutableStateListOf<String>() }
    val clipboard = LocalClipboard.current
    val scope = androidx.compose.runtime.rememberCoroutineScope()
    val list = rememberLazyListState()
    val expanded = store.screenExpanded && store.screenChat?.id == id
    val panel = panelHeight(LocalConfiguration.current.screenWidthDp.dp)

    LaunchedEffect(ch.turns.size, ch.turns.lastOrNull()?.steps?.size, ch.turns.lastOrNull()?.a?.size) {
        if (ch.turns.isNotEmpty()) list.animateScrollToItem(ch.turns.size)
    }

    Column(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surface)) {
        if (expanded) Spacer(Modifier.height(panel + 8.dp))
        TopAppBar(
            windowInsets = if (expanded) WindowInsets(0) else if (store.screenChat?.id == id) WindowInsets.statusBarsIgnoringVisibility else androidx.compose.material3.TopAppBarDefaults.windowInsets,
            navigationIcon = { IconButton({ store.pop() }) { Sym(R.drawable.ms_arrow_back, tint = MaterialTheme.colorScheme.onSurface) } },
            title = {
                Column {
                    Text(ch.t, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                        ComputerMark(c, 13.dp, ch.st == ChatState.WORKING, store.shapes)
                        Text("${c.name} · ${ch.folderName}", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                    }
                }
            },
            actions = {
                Box {
                    IconButton({ menu = true }) { Sym(R.drawable.ms_more_vert) }
                    DropdownMenu(menu, { menu = false }) {
                        if (store.capabilities.chatEditing) DropdownMenuItem({ Text("Rename") }, { menu = false; renaming = true }, leadingIcon = { Sym(R.drawable.ms_drive_file_rename_outline) })
                        if (store.capabilities.terminal) DropdownMenuItem({ Text("Open terminal") }, { menu = false; store.push(Route.TerminalR(c.id, ch.f)) },
                            leadingIcon = { Sym(R.drawable.ms_terminal) }, enabled = c.status.isUp)
                        DropdownMenuItem({ Text("Show in Files") }, {
                            menu = false
                            store.push(ch.f?.let { Route.FolderR(c.id, it.split("/")) } ?: Route.ComputerR(c.id))
                        }, leadingIcon = { Sym(R.drawable.ms_folder_filled) })
                        if (c.isCloud) DropdownMenuItem({ Text("Show screen") }, { menu = false; store.screenExpanded = true },
                            leadingIcon = { Sym(R.drawable.ms_screenshot_monitor) })
                        DropdownMenuItem({ Text("Copy link") }, {
                            menu = false
                            scope.launch { clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("chat", "https://puppyone.ai/c/${ch.id}"))) }
                        }, leadingIcon = { Sym(R.drawable.ms_link) })
                        if (store.capabilities.chatEditing) HorizontalDivider()
                        if (store.capabilities.chatEditing) DropdownMenuItem({ Text("Delete") }, { menu = false; deleting = true }, leadingIcon = { Sym(R.drawable.ms_delete) })
                    }
                }
            },
        )
        Box(Modifier.weight(1f)) {
            LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 24.dp)) {
                if (ch.turns.isEmpty() && !store.isSample && !ch.id.startsWith("new-")) item {
                    Box(Modifier.fillMaxWidth().padding(top = 160.dp), contentAlignment = Alignment.Center) { Spinner(28.dp) }
                } else if (ch.turns.isEmpty()) item { EmptyChat(ch, c) }
                items(ch.turns, key = { it.id }) { t ->
                    TurnView(store, ch, c, t, active = t.id == ch.activityTurn?.id, openTimeline = { timeline = t })
                }
                item { Spacer(Modifier.height(1.dp)) }
            }
        }
        Column(Modifier.navigationBarsPadding().imePadding()) {
            StatusBanner(store, ch, c)
            if (!store.isSample && ch.agent != Agent.PUPPY) {
                store.agentsInfo(c.id)?.status?.let { status ->
                    AgentSetupCard(store, c.id, status, Modifier.padding(horizontal = 12.dp, vertical = 4.dp))
                }
            }
            ch.error?.let { error ->
                Row(Modifier.padding(horizontal = 20.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(error, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 3, modifier = Modifier.weight(1f))
                    ch.turns.firstNotNullOfOrNull { it.retryId }?.let { retry ->
                        TextButton({ store.retryRefused(ch.id, retry) }) { Text("Retry") }
                    }
                }
            }
            if (ch.st == ChatState.APPROVAL && approvalDismissed) {
                Surface(color = MaterialTheme.colorScheme.primaryContainer, shape = RoundedCornerShape(16.dp),
                    modifier = Modifier.padding(horizontal = 12.dp, vertical = 4.dp).fillMaxWidth().clickable { approvalDismissed = false }) {
                    Row(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        AgentMark(ch.agent, 20.dp)
                        Text("${ch.agent.label} wants to run a command", Modifier.weight(1f), color = MaterialTheme.colorScheme.onPrimaryContainer, maxLines = 1)
                        Text("Review", fontWeight = FontWeight.Medium, color = MaterialTheme.colorScheme.primary)
                    }
                }
            }
            if (ch.needsAnswer) {
                Text("Open this chat on your computer to answer the Agent’s question.",
                    style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(horizontal = 20.dp))
            }
            if (ch.teammate) {
                Text("This chat is read-only.", modifier = Modifier.padding(16.dp))
            } else Composer(store, ch, draft, { draft = it }, attachments, pickAgent = { agentSheet = true }, attach = { attachSheet = true }) {
                if (store.send(ch.id, draft.trim(), attachments.toList())) {
                    draft = ""
                    attachments.clear()
                }
            }
        }
    }

    if (ch.st == ChatState.APPROVAL && !approvalDismissed) ch.activityTurn?.ask?.let { ask ->
        val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
        ModalBottomSheet({ approvalDismissed = true }, sheetState = sheet) {
            Column(Modifier.padding(horizontal = 24.dp).padding(bottom = 24.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    AgentMark(ch.agent, 28.dp)
                    Text("${ch.agent.label} wants to run", style = MaterialTheme.typography.headlineSmall)
                }
                Text(ask.cmd, fontFamily = FontFamily.Monospace, fontSize = 15.sp,
                    modifier = Modifier.padding(vertical = 16.dp).fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainerHigh, RoundedCornerShape(12.dp)).padding(14.dp))
                Text(ask.d, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Spacer(Modifier.height(24.dp))
                val actions = ch.approvalActions ?: return@Column
                if (actions.resolving) Text("Waiting for confirmation…")
                if (actions.once) {
                    Button({ store.decide(ch.id, Decision.ONCE, ch.approvalId) },
                        Modifier.fillMaxWidth().height(48.dp), enabled = !actions.resolving) { Text("Allow once") }
                }
                if (actions.always) {
                    Spacer(Modifier.height(8.dp))
                    OutlinedButton({ store.decide(ch.id, Decision.ALWAYS, ch.approvalId) },
                        Modifier.fillMaxWidth().height(48.dp), enabled = !actions.resolving) { Text("Always allow") }
                }
                if (actions.deny) {
                    Spacer(Modifier.height(8.dp))
                    TextButton({ store.decide(ch.id, Decision.DENY, ch.approvalId) },
                        Modifier.fillMaxWidth().height(48.dp), enabled = !actions.resolving) { Text("Deny") }
                }
            }
        }
    }
    if (agentSheet) AgentSheet(store, ch) { agentSheet = false }
    if (attachSheet) AttachSheet({ attachSheet = false }) { attachments.add(it) }
    timeline?.let { t -> TimelineSheet(t) { timeline = null } }
    if (renaming) RenameDialog("Rename chat", ch.t, { renaming = false }) { store.renameChat(ch.id, it) }
    if (deleting) ConfirmDialog("Delete this chat?", "Its messages are deleted. Files the Agent changed stay.", "Delete", { deleting = false }) { store.deleteChat(ch.id) }
}

@Composable
private fun EmptyChat(ch: Chat, c: Computer) {
    Column(Modifier.fillMaxWidth().padding(top = 80.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        AgentMark(ch.agent, 40.dp, MarkRole.Brand)
        Text("${ch.agent.label} works in ${ch.folderName}", style = MaterialTheme.typography.titleMedium)
        Text("on ${c.name}", color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun TurnView(store: Store, ch: Chat, c: Computer, t: Turn, active: Boolean, openTimeline: () -> Unit) {
    val working = active && ch.st == ChatState.WORKING
    Column(Modifier.fillMaxWidth().padding(vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        // what you asked
        Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.End) {
            if (t.attachments.isNotEmpty()) Row(horizontalArrangement = Arrangement.spacedBy(6.dp), modifier = Modifier.padding(bottom = 6.dp)) {
                t.attachments.forEach { a ->
                    Row(Modifier.background(MaterialTheme.colorScheme.surfaceContainerHigh, RoundedCornerShape(8.dp)).padding(horizontal = 10.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        Sym(R.drawable.ms_attach_file, 16.dp); Text(a, style = MaterialTheme.typography.labelMedium, maxLines = 1)
                    }
                }
            }
            Text(t.u, style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSecondaryContainer,
                modifier = Modifier.widthIn(max = 300.dp).background(MaterialTheme.colorScheme.secondaryContainer, RoundedCornerShape(20.dp, 20.dp, 4.dp, 20.dp))
                    .padding(horizontal = 16.dp, vertical = 10.dp))
            if (t.queued) Text("Waiting for ${c.name}", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 4.dp))
        }
        if (t.queued) return@Column
        // where the time went
        val secs = if (working) rememberElapsed(t.startedAt) else t.worked ?: t.total ?: 0.0
        Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).clickable(onClick = openTimeline).padding(vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Text(if (working) "Working for ${clock(secs)}" else "Worked for ${fmtSeconds(Math.round(secs).toDouble())}",
                style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Ribbon(t.tl, working, Modifier.height(5.dp))
            Spacer(Modifier.weight(1f))
            Sym(R.drawable.ms_chevron_right, 18.dp)
        }
        t.steps.forEach { s -> StepRow(store, c, s) }
        if (working && t.steps.none { it.live }) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp),
            modifier = Modifier.padding(vertical = 6.dp)) {
            Spinner(16.dp); Text("Thinking…", color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
        }
        if (t.mdBlocks.isNotEmpty()) MarkdownBlocksView(t.mdBlocks, Modifier.padding(top = 8.dp))
        else if (t.a.isNotEmpty()) Blocks(t.a, Modifier.padding(top = 8.dp))
    }
}

@Composable
private fun StepRow(store: Store, c: Computer, s: Step) {
    var open by remember { mutableStateOf(false) }
    val canOpen = s.out != null || s.list != null
    Column(Modifier.fillMaxWidth().animateContentSize()) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 36.dp).clip(RoundedCornerShape(8.dp)).clickable {
                val d = s.diff
                if (s.k == StepKind.EDIT && d != null) store.push(Route.DiffR(d.getOrNull(0) ?: c.id, d.getOrNull(1), d.getOrNull(2) ?: s.o))
                else if (canOpen) open = !open
            },
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Sym(when (s.k) { StepKind.EXPLORE -> R.drawable.ms_explore; StepKind.RUN -> R.drawable.ms_terminal; StepKind.EDIT -> R.drawable.ms_edit; StepKind.THINK -> R.drawable.ms_schedule }, 18.dp)
            Text(s.v, style = MaterialTheme.typography.bodyMedium)
            Text(s.o, fontFamily = FontFamily.Monospace, fontSize = 13.sp, color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            if (s.live) Spinner(16.dp)
            else s.m?.let { Text(it, style = MaterialTheme.typography.labelSmall, color = if (s.failed) Red else MaterialTheme.colorScheme.onSurfaceVariant) }
        }
        if (open) {
            val text = s.out ?: s.list?.joinToString("\n") ?: ""
            Box(Modifier.padding(start = 28.dp, top = 4.dp, bottom = 8.dp).fillMaxWidth()
                .background(MaterialTheme.colorScheme.surfaceContainerHigh, RoundedCornerShape(12.dp)).horizontalScroll(rememberScrollState()).padding(12.dp)) {
                Text(text, fontFamily = FontFamily.Monospace, fontSize = 12.sp, lineHeight = 17.sp)
            }
        }
    }
}

@Composable
private fun Composer(
    store: Store, ch: Chat, draft: String, onDraft: (String) -> Unit, attachments: MutableList<String>,
    pickAgent: () -> Unit, attach: () -> Unit, send: () -> Unit,
) {
    val working = ch.st == ChatState.WORKING
    Box(Modifier.fillMaxWidth().background(Brush.verticalGradient(listOf(Color.Transparent, MaterialTheme.colorScheme.surface)))) {
        Surface(shape = RoundedCornerShape(28.dp), color = MaterialTheme.colorScheme.surfaceContainerHigh,
            modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp)) {
            Column(Modifier.padding(start = 8.dp, end = 8.dp, top = 14.dp, bottom = 8.dp)) {
                if (attachments.isNotEmpty()) Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 8.dp, vertical = 4.dp),
                    horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    attachments.forEach { a ->
                        Row(Modifier.background(MaterialTheme.colorScheme.surfaceContainerHighest, RoundedCornerShape(8.dp)).padding(start = 10.dp, end = 4.dp),
                            verticalAlignment = Alignment.CenterVertically) {
                            Text(a, style = MaterialTheme.typography.labelMedium, maxLines = 1)
                            IconButton({ attachments.remove(a) }, Modifier.size(28.dp)) { Sym(R.drawable.ms_close, 16.dp) }
                        }
                    }
                }
                Box(Modifier.padding(horizontal = 8.dp).fillMaxWidth()) {
                    if (draft.isEmpty()) Text(if (working) "Add to the queue" else "Ask ${ch.agent.label}…", color = MaterialTheme.colorScheme.onSurfaceVariant,
                        style = MaterialTheme.typography.bodyLarge)
                    BasicTextField(draft, onDraft, textStyle = MaterialTheme.typography.bodyLarge.copy(color = MaterialTheme.colorScheme.onSurface),
                        cursorBrush = SolidColor(MaterialTheme.colorScheme.primary), maxLines = 6, modifier = Modifier.fillMaxWidth())
                }
                Row(Modifier.padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (store.capabilities.attachments) IconButton(attach, Modifier.size(40.dp)) { Sym(R.drawable.ms_add) }
                    Spacer(Modifier.weight(1f))
                    Row(Modifier.clip(RoundedCornerShape(8.dp)).clickable(enabled = !working && ch.st != ChatState.APPROVAL, onClick = pickAgent).padding(horizontal = 8.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        AgentMark(ch.agent, 18.dp)
                        Text(ch.agent.label, style = MaterialTheme.typography.labelLarge)
                        Sym(R.drawable.ms_arrow_drop_down, 20.dp)
                    }
                    Spacer(Modifier.width(4.dp))
                    if (working && draft.isBlank()) {
                        FilledIconButton({ store.stop(ch.id) }) { Sym(R.drawable.ms_stop_filled, 22.dp, tint = MaterialTheme.colorScheme.onPrimary) }
                    } else {
                        FilledIconButton(send, enabled = draft.isNotBlank(), colors = IconButtonDefaults.filledIconButtonColors()) {
                            Sym(R.drawable.ms_arrow_upward, 20.dp, tint = if (draft.isNotBlank()) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun StatusBanner(store: Store, ch: Chat, c: Computer) {
    val text = c.computeIssue ?: when (c.status) {
        Status.PAUSING, Status.RETAINED -> c.status.label
        Status.OFFLINE -> "${c.name} is offline. Messages wait until it’s back."
        Status.ASLEEP -> "${c.name} is asleep. It wakes when you send."
        Status.WAKING -> "Waking ${c.name}…"
        Status.RESTARTING -> "Restarting ${c.name}…"
        else -> return
    }
    Row(Modifier.padding(horizontal = 16.dp, vertical = 4.dp).fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        if (c.status == Status.WAKING || c.status == Status.RESTARTING) Spinner(14.dp) else StatusDot(c.status)
        Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
        if (c.status == Status.ASLEEP) TextButton({ store.wake(c.id) }) { Text("Wake") }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AgentSheet(store: Store, ch: Chat, dismiss: () -> Unit) {
    LaunchedEffect(ch.c) {
        if (!store.isSample) store.probeAgents(ch.c)
    }
    val info = if (!store.isSample) store.agentsInfo(ch.c) else null
    val selectedCli = if (ch.agent != Agent.PUPPY) info?.clis?.firstOrNull { it.id == ch.a } else null
    ModalBottomSheet(dismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.padding(bottom = 24.dp)) {
            if (!store.isSample && ch.agent != Agent.PUPPY) {
                info?.status?.let { status ->
                    AgentSetupCard(store, ch.c, status, Modifier.padding(horizontal = 16.dp, vertical = 6.dp))
                }
            }
            GroupHeader("Agent")
            if (store.computer(ch.c)?.personal == true) {
                ListItem(headlineContent = { Text(ch.agent.label) }, leadingContent = { AgentMark(ch.agent, 24.dp) })
            } else if (store.isSample) {
                store.agents(ch.c).forEach { a ->
                    ListItem(
                        headlineContent = { Text(a.label) },
                        leadingContent = { AgentMark(a, 24.dp) },
                        trailingContent = { RadioButton(ch.agent == a, { store.setAgent(ch.id, a, a.models.first()) }) },
                        modifier = Modifier.clickable { store.setAgent(ch.id, a, a.models.first()) },
                    )
                }
                if (ch.agent.models.size > 1) {
                    GroupHeader("Model")
                    ch.agent.models.forEach { m ->
                        ListItem(headlineContent = { Text(m) },
                            trailingContent = { RadioButton((ch.model ?: ch.agent.models.first()) == m, { store.setAgent(ch.id, ch.agent, m) }) },
                            modifier = Modifier.clickable { store.setAgent(ch.id, ch.agent, m) })
                    }
                }
            } else {
                val pinned = ch.sessionId != null || !ch.id.startsWith("new-") || ch.turns.isNotEmpty()
                if (!pinned || ch.agent == Agent.PUPPY) ListItem(
                    headlineContent = { Text(Agent.PUPPY.label) },
                    leadingContent = { AgentMark(Agent.PUPPY, 24.dp) },
                    trailingContent = { RadioButton(ch.agent == Agent.PUPPY, { store.setAgent(ch.id, Agent.PUPPY, null, null) }) },
                    modifier = Modifier.clickable { store.setAgent(ch.id, Agent.PUPPY, null, null) },
                )
                if (info != null && !info.unsupported) {
                    info.clis.forEach { cli ->
                        val a = Agent.of(agentKey(cli.id))
                        if (pinned && a != ch.agent) return@forEach
                        ListItem(
                            headlineContent = { Text(cli.label) },
                            leadingContent = { AgentMark(a, 24.dp) },
                            trailingContent = {
                                RadioButton(ch.agent == a, { store.setAgent(ch.id, a, cli.selectedModel, cli.selectedEffort) })
                            },
                            modifier = Modifier.clickable { store.setAgent(ch.id, a, cli.selectedModel, cli.selectedEffort) },
                        )
                    }
                }
                if (selectedCli != null && selectedCli.loggedIn && selectedCli.models.isNotEmpty()) {
                    GroupHeader("Model")
                    selectedCli.models.forEach { m ->
                        val active = (ch.model ?: selectedCli.selectedModel) == m.id
                        ListItem(
                            headlineContent = { Text(m.label) },
                            trailingContent = { RadioButton(active, { store.setAgent(ch.id, ch.agent, m.id, ch.effort ?: m.defaultEffort) }) },
                            modifier = Modifier.clickable { store.setAgent(ch.id, ch.agent, m.id, ch.effort ?: m.defaultEffort) },
                        )
                    }
                    val activeModel = selectedCli.models.firstOrNull { it.id == (ch.model ?: selectedCli.selectedModel) }
                    if (activeModel != null && activeModel.efforts.isNotEmpty()) {
                        GroupHeader("Reasoning effort")
                        activeModel.efforts.forEach { eff ->
                            val active = (ch.effort ?: selectedCli.selectedEffort ?: activeModel.defaultEffort) == eff
                            ListItem(
                                headlineContent = { Text(eff) },
                                trailingContent = { RadioButton(active, { store.setAgent(ch.id, ch.agent, activeModel.id, eff) }) },
                                modifier = Modifier.clickable { store.setAgent(ch.id, ch.agent, activeModel.id, eff) },
                            )
                        }
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AttachSheet(dismiss: () -> Unit, add: (String) -> Unit) {
    val ctx = LocalContext.current
    fun name(uri: Uri?): String? = uri?.let {
        ctx.contentResolver.query(it, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
            ?: it.lastPathSegment
    }
    val photo = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { u -> name(u)?.let(add); dismiss() }
    val file = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { u -> name(u)?.let(add); dismiss() }
    ModalBottomSheet(dismiss) {
        Column(Modifier.padding(bottom = 24.dp)) {
            ListItem(headlineContent = { Text("Photos") }, leadingContent = { Sym(R.drawable.ms_image) },
                modifier = Modifier.clickable { photo.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) })
            ListItem(headlineContent = { Text("Files") }, leadingContent = { Sym(R.drawable.ms_attach_file) },
                modifier = Modifier.clickable { file.launch(arrayOf("*/*")) })
            ListItem(headlineContent = { Text("Camera") }, leadingContent = { Sym(R.drawable.ms_photo_camera) },
                modifier = Modifier.clickable { add("Photo.jpg"); dismiss() })
        }
    }
}

/** Where an Agent's time went: lanes by kind of work, or the list in order. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun TimelineSheet(t: Turn, dismiss: () -> Unit) {
    var tab by remember { mutableStateOf(0) }
    val total = maxOf(t.tl.lastOrNull()?.end ?: 1.0, 1.0)
    val lanes = listOf("think" to "Thinking", "explore" to "Looking", "run" to "Running", "edit" to "Editing")
    ModalBottomSheet(dismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.padding(bottom = 24.dp)) {
            Text("Worked for ${fmtSeconds(Math.round(t.worked ?: total).toDouble())}", style = MaterialTheme.typography.titleLarge, modifier = Modifier.padding(horizontal = 24.dp))
            SecondaryTabRow(tab, Modifier.padding(top = 12.dp)) {
                Tab(tab == 0, { tab = 0 }, text = { Text("Lanes") })
                Tab(tab == 1, { tab = 1 }, text = { Text("In order") })
            }
            if (tab == 0) Column(Modifier.padding(24.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                lanes.forEach { (kind, name) ->
                    val spans = t.tl.filter { it.kind == kind }
                    val secs = spans.sumOf { it.end - it.start }
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Text(name, style = MaterialTheme.typography.labelLarge, modifier = Modifier.width(64.dp))
                        BoxWithConstraints(Modifier.weight(1f).height(14.dp).background(MaterialTheme.colorScheme.surfaceContainerHigh, RoundedCornerShape(3.dp))) {
                            spans.forEach { s ->
                                Box(Modifier.offset(x = maxWidth * (s.start / total).toFloat()).width(maxOf(2.dp, maxWidth * ((s.end - s.start) / total).toFloat()))
                                    .height(14.dp).background(RIBBON[kind] ?: Color.Gray, RoundedCornerShape(3.dp)))
                            }
                        }
                        Text(fmtSeconds(Math.round(secs).toDouble()), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.width(56.dp))
                    }
                }
            } else LazyColumn(Modifier.heightIn(max = 420.dp)) {
                items(t.tl) { s ->
                    ListItem(
                        leadingContent = { Box(Modifier.size(10.dp).background(RIBBON[s.kind] ?: Color.Gray, CircleShape)) },
                        headlineContent = { Text(s.label.ifEmpty { s.kind }, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                        trailingContent = { Text("${clock(s.start)} · ${fmtSeconds(Math.round((s.end - s.start) * 10) / 10.0)}", style = MaterialTheme.typography.labelSmall) },
                    )
                }
            }
        }
    }
}
