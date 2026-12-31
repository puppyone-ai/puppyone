package ai.puppyone.mobile.ui

import ai.puppyone.mobile.R
import ai.puppyone.mobile.model.Agent
import ai.puppyone.mobile.model.Commit
import ai.puppyone.mobile.model.Computer
import ai.puppyone.mobile.model.ComputerTab
import ai.puppyone.mobile.model.FileChange
import ai.puppyone.mobile.model.FileNode
import ai.puppyone.mobile.model.Route
import ai.puppyone.mobile.model.Status
import ai.puppyone.mobile.model.Store
import android.content.Intent
import android.webkit.WebView
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BackBar(store: Store, title: @Composable () -> Unit, actions: @Composable () -> Unit = {}) {
    TopAppBar(
        title = title,
        navigationIcon = { IconButton({ store.pop() }) { Sym(R.drawable.ms_arrow_back, tint = MaterialTheme.colorScheme.onSurface) } },
        actions = { actions() },
    )
}

@Composable
fun TwoLine(title: String, sub: String) {
    Column {
        Text(title, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(sub, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** One computer: its files, its screen, what changed on it, and its settings. */
@Composable
fun ComputerScreen(store: Store, cid: String) {
    val c = store.computer(cid) ?: return
    var menu by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf(false) }
    var look by remember { mutableStateOf(false) }
    var restart by remember { mutableStateOf(false) }
    var delete by remember { mutableStateOf(false) }
    val tabs = ComputerTab.entries.filter { (it != ComputerTab.SETTINGS || store.capabilities.computerAdmin) &&
        (it != ComputerTab.FILES && it != ComputerTab.HISTORY || store.capabilities.remoteContent || store.capabilities.localContent) &&
        (it != ComputerTab.SCREEN || store.capabilities.liveScreen || store.capabilities.previewScreen) &&
        (it != ComputerTab.HISTORY || !c.personal) && (it != ComputerTab.CHATS || (c.personal && c.folders.isNotEmpty())) }
    val tab = store.computerTab[cid]?.takeIf { it in tabs } ?: tabs.first()
    Scaffold(topBar = {
        BackBar(store, title = {
            Column {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    ComputerMark(c, 18.dp, store.isBusy(cid), store.shapes)
                    Text(c.name, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                    StatusDot(c.status)
                    Text(if (c.isCloud) c.statusText + (c.region?.let { " · $it" } ?: "") else c.statusText,
                        style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }) {
            Box {
                IconButton({ menu = true }) { Sym(R.drawable.ms_more_vert) }
                DropdownMenu(menu, { menu = false }) {
                    if (!c.personal || (c.status.isUp && c.folders.isNotEmpty())) DropdownMenuItem({ Text("New chat here") }, { menu = false; store.push(Route.NewChatR(cid)) }, leadingIcon = { Sym(R.drawable.ms_edit_square) })
                    if (store.capabilities.terminal) DropdownMenuItem({ Text("Open terminal") }, { menu = false; store.push(Route.TerminalR(cid, null)) },
                        leadingIcon = { Sym(R.drawable.ms_terminal) }, enabled = c.status.isUp)
                    if (c.isCloud && store.capabilities.computerAdmin) {
                        if (c.status == Status.ASLEEP) DropdownMenuItem({ Text("Wake") }, { menu = false; store.wake(cid) }, leadingIcon = { Sym(R.drawable.ms_power_settings_new) })
                        else DropdownMenuItem({ Text("Sleep") }, { menu = false; store.sleep(cid) }, leadingIcon = { Sym(R.drawable.ms_bedtime) }, enabled = c.status.isUp)
                    }
                    if (store.capabilities.computerAdmin) HorizontalDivider()
                    if (store.capabilities.computerAdmin) DropdownMenuItem({ Text("Rename") }, { menu = false; renaming = true }, leadingIcon = { Sym(R.drawable.ms_drive_file_rename_outline) })
                    if (store.capabilities.computerAdmin) DropdownMenuItem({ Text("Change look") }, { menu = false; look = true }, leadingIcon = { Sym(R.drawable.ms_palette) })
                }
            }
        }
    }) { pad ->
        Column(Modifier.padding(top = pad.calculateTopPadding()).fillMaxSize()) {
            PrimaryTabRow(tabs.indexOf(tab)) {
                tabs.forEach { t ->
                    Tab(tab == t, { store.computerTab[cid] = t }, text = { Text(if (t == ComputerTab.HISTORY && !c.isCloud) "Changes" else t.label) })
                }
            }
            val padding = PaddingValues(bottom = pad.calculateBottomPadding() + 24.dp)
            if (tab == ComputerTab.CHATS) {
                ServerChats(store, c, padding)
                return@Column
            }
            LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
                when (tab) {
                    ComputerTab.CHATS -> Unit
                    ComputerTab.FILES -> if (store.capabilities.localContent) filesTab(store, c) else item { CoreFilesTab(store, c) }
                    ComputerTab.SCREEN -> item { ScreenTab(store, c) }
                    ComputerTab.HISTORY -> when {
                        store.capabilities.remoteContent -> item { CoreHistoryTab(store, c) }
                        c.isCloud -> historyTab(store, c)
                        else -> changesTab(store, c)
                    }
                    ComputerTab.SETTINGS -> item { SettingsTab(store, c, { renaming = true }, { look = true }, { restart = true }, { delete = true }) }
                }
            }
        }
    }
    if (renaming) RenameDialog("Rename computer", c.name, { renaming = false }) { store.renameComputer(cid, it) }
    if (look) LookSheet(store, c) { look = false }
    if (restart) ConfirmDialog("Restart ${c.name}?", "Agents working on it stop. Files stay.", "Restart", { restart = false }) { store.restart(cid) }
    if (delete) ConfirmDialog(
        if (c.isCloud) "Delete ${c.name}?" else "Remove ${c.name}?",
        if (c.isCloud) "Its files and chats are deleted for good." else "PuppyOne stops showing it here. Nothing on the computer is deleted.",
        if (c.isCloud) "Delete" else "Remove", { delete = false },
    ) { store.deleteComputer(cid) }
}

// MARK: files

private fun LazyListScope.filesTab(store: Store, c: Computer) {
    when (c.status) {
        Status.OFFLINE -> item { Empty(R.drawable.ms_cloud, "${c.name} is offline", "Files show again when it’s back. Last seen ${c.seen ?: "a while ago"}.") }
        Status.CREATING -> item {
            Column(Modifier.padding(24.dp)) {
                Text("Setting up ${c.name}…")
                LinearProgressIndicator({ store.createProgress[c.id] ?: 0f }, Modifier.fillMaxWidth().padding(top = 12.dp))
            }
        }
        else -> {
            val roots = store.rootFolders(c.id)
            roots.forEachIndexed { i, top ->
                item(key = "t" + top.n) { TopFolder(store, c, top, i == 0) }
            }
        }
    }
}

@Composable
private fun TopFolder(store: Store, c: Computer, top: FileNode, first: Boolean) {
    var open by remember(c.id, top.n) { mutableStateOf(first) }
    Column {
        Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).clickable { open = !open }.padding(start = 16.dp, end = 24.dp, top = 8.dp, bottom = 8.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            Sym(R.drawable.ms_folder_filled)
            Column(Modifier.weight(1f)) {
                Text(top.n, style = MaterialTheme.typography.bodyLarge, maxLines = 1)
                Text("${top.itemCount} · ${top.d}", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Sym(R.drawable.ms_expand_more, modifier = Modifier.rotate(if (open) 180f else 0f))
        }
        if (open) (top.kids ?: emptyList()).forEach { n ->
            FileItem(n, Modifier.padding(start = 40.dp)) {
                store.push(if (n.isFolder) Route.FolderR(c.id, listOf(top.n, n.n)) else Route.FileR(c.id, listOf(top.n, n.n)))
            }
        }
    }
}

@Composable
fun FileItem(n: FileNode, modifier: Modifier = Modifier, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(onClick = onClick).then(modifier).heightIn(min = 52.dp).padding(start = 16.dp, end = 24.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
        FileIcon(n, 22.dp)
        Text(n.n, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
        Text(if (n.isFolder) n.itemCount else n.sz ?: "", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
fun Empty(icon: Int, title: String, body: String, action: (@Composable () -> Unit)? = null) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 32.dp, vertical = 48.dp), horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Sym(icon, 40.dp)
        Text(title, style = MaterialTheme.typography.titleMedium)
        Text(body, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
        action?.let { Spacer(Modifier.height(6.dp)); it() }
    }
}

/** A folder anywhere below a computer's top folders. */
@Composable
fun FolderScreen(store: Store, cid: String, path: List<String>) {
    val n = store.node(cid, path)
    Scaffold(
        topBar = {
            BackBar(store, { TwoLine(path.last(), store.computer(cid)?.name ?: "") }) {
                IconButton({ store.push(Route.TerminalR(cid, path.joinToString("/"))) }) { Sym(R.drawable.ms_terminal) }
            }
        },
        floatingActionButton = {
            ExtendedFloatingActionButton(onClick = { store.push(Route.NewChatR(cid, path.joinToString("/"))) },
                icon = { Sym(R.drawable.ms_edit_square, tint = MaterialTheme.colorScheme.onPrimaryContainer) }, text = { Text("New chat here") })
        },
    ) { pad ->
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = pad.calculateTopPadding(), bottom = 96.dp)) {
            val kids = n?.kids ?: emptyList()
            if (kids.isEmpty()) item { Empty(R.drawable.ms_folder_filled, "Empty folder", "Ask an Agent to make something here.") }
            items(kids, key = { it.n }) { k -> FileItem(k) { store.push(if (k.isFolder) Route.FolderR(cid, path + k.n) else Route.FileR(cid, path + k.n)) } }
        }
    }
}

/** A file: web pages render, Markdown reads, code shows its lines. */
@Composable
fun FileScreen(store: Store, cid: String, path: List<String>) {
    val node = store.node(cid, path)
    val body = store.bodies["$cid:${path.joinToString("/")}"]
    val ctx = LocalContext.current
    var menu by remember { mutableStateOf(false) }
    val ask = { store.push(Route.NewChatR(cid, path.dropLast(1).joinToString("/"), "看一下 ${node?.n ?: ""}：")) }
    Scaffold(topBar = {
        BackBar(store, { TwoLine(path.last(), "${store.computer(cid)?.name ?: ""} · ${node?.sz ?: ""}") }) {
            Box {
                IconButton({ menu = true }) { Sym(R.drawable.ms_more_vert) }
                DropdownMenu(menu, { menu = false }) {
                    DropdownMenuItem({ Text("Ask about this file") }, { menu = false; ask() }, leadingIcon = { Sym(R.drawable.ms_edit_square) })
                    DropdownMenuItem({ Text("Share") }, {
                        menu = false
                        val text = body?.lines?.joinToString("\n") ?: body?.blocks?.joinToString("\n") { it.text } ?: path.joinToString("/")
                        ctx.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text), null))
                    }, leadingIcon = { Sym(R.drawable.ms_link) })
                    if (path.size > 1) DropdownMenuItem({ Text("Show in folder") }, { menu = false; store.push(Route.FolderR(cid, path.dropLast(1))) },
                        leadingIcon = { Sym(R.drawable.ms_folder_filled) })
                }
            }
        }
    }) { pad ->
        Box(Modifier.padding(top = pad.calculateTopPadding()).fillMaxSize()) {
            when (body?.kind) {
                "html" -> {
                    val dark = MaterialTheme.colorScheme.surface.red < 0.5f
                    AndroidView({ WebView(it).apply { setBackgroundColor(0); loadDataWithBaseURL(null, FitnessPage.html(dark), "text/html", "utf-8", null) } },
                        Modifier.fillMaxSize().navigationBarsPadding())
                }
                "md" -> SelectionContainer {
                    Blocks(body.blocks ?: emptyList(), Modifier.verticalScroll(rememberScrollState()).padding(20.dp).navigationBarsPadding())
                }
                "code" -> SelectionContainer {
                    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).horizontalScroll(rememberScrollState()).padding(16.dp).navigationBarsPadding()) {
                        (body.lines ?: emptyList()).forEachIndexed { i, l ->
                            Row {
                                Text("${i + 1}", fontFamily = FontFamily.Monospace, fontSize = 13.sp, color = MaterialTheme.colorScheme.outline,
                                    modifier = Modifier.width(28.dp), textAlign = androidx.compose.ui.text.style.TextAlign.End)
                                Spacer(Modifier.width(14.dp))
                                Text(l.ifEmpty { " " }, fontFamily = FontFamily.Monospace, fontSize = 13.sp, lineHeight = 20.sp, softWrap = false)
                            }
                        }
                    }
                }
                else -> Empty(node?.kind?.let(::kindIcon) ?: R.drawable.ms_description, node?.n ?: "File",
                    "${node?.sz ?: ""} · Edited ${node?.d ?: ""}\nNo preview on the phone. Ask an Agent about it.") {
                    Button(ask) { Text("Ask about this file") }
                }
            }
        }
    }
}

/** The page the sample's Agent built: weekly training volume. */
object FitnessPage {
    private val weeks = listOf(40, 55, 48, 62, 58, 70, 66, 82)
    fun html(dark: Boolean): String {
        val bars = weeks.mapIndexed { i, v -> "<div class=b><i style='height:$v%'></i><span>W${i + 1}</span></div>" }.joinToString("")
        val bg = if (dark) "#111318" else "#F9F9FF"; val fg = if (dark) "#E2E2E9" else "#191C20"; val card = if (dark) "#1D2024" else "#EDEDF4"
        return """
        <!doctype html><meta name=viewport content='width=device-width,initial-scale=1'>
        <style>
        body{font:16px Roboto,system-ui,sans-serif;margin:0;padding:20px;background:$bg;color:$fg}
        h1{font-size:28px;font-weight:400;margin:0 0 4px} p{margin:0;color:#8A8782}
        .card{margin-top:22px;padding:18px;border-radius:16px;background:$card}
        .chart{display:flex;align-items:flex-end;gap:10px;height:200px;margin-top:14px}
        .b{flex:1;height:100%;display:flex;flex-direction:column;justify-content:flex-end;align-items:center;gap:6px}
        .b i{display:block;width:100%;border-radius:6px 6px 2px 2px;background:#2a78d6}
        .b:last-child i{background:#1baf7a} .b span{font-size:12px;color:#8A8782}
        .stats{display:flex;gap:12px;margin-top:14px} .stats div{flex:1;padding:14px;border-radius:14px;background:$card}
        .stats b{display:block;font-size:22px;font-weight:500}
        </style>
        <h1>我的健身</h1><p>最近 8 周训练量（kg）</p>
        <div class=card><b>每周训练量</b><div class=chart>$bars</div></div>
        <div class=stats><div><b>82 kg</b>本周</div><div><b>+105%</b>8 周涨幅</div><div><b>214</b>条记录</div></div>
        """.trimIndent()
    }
}

// MARK: screen

@Composable
private fun ScreenTab(store: Store, c: Computer) {
    var full by remember { mutableStateOf(false) }
    when {
        c.personal && !c.status.isUp -> Empty(R.drawable.ms_desktop_windows, c.statusText, "Check computer access on ${c.name}.")
        store.capabilities.computerAdmin && c.status == Status.ASLEEP -> Empty(R.drawable.ms_bedtime, "${c.name} is asleep", "It wakes in a few seconds.") {
            Button({ store.wake(c.id) }) { Text("Wake") }
        }
        store.capabilities.previewScreen && !c.status.isUp -> Column(Modifier.fillMaxWidth().padding(48.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Spinner(28.dp); Text(c.status.label, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        else -> {
            val input = store.screens.input(c.id)
            val mine = input.enabled
            androidx.compose.runtime.DisposableEffect(input) { onDispose { input.release() } }
            Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                ScreenWithControl(store, c.id, Modifier.clip(RoundedCornerShape(14.dp)))
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Box(Modifier.size(7.dp).background(if (mine) Orange else Green, CircleShape))
                    Text(when {
                        mine -> "Input enabled. Agents may still use the screen."
                        store.capabilities.previewScreen || store.screens.feed(c.id).state is uniffi.po_mobile.ScreenState.Live -> "Live"
                        else -> "Not connected"
                    }, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                if (c.personal && store.capabilities.liveScreen) ScreenDisplayMenu(store, c.id)
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Button(input::toggle, Modifier.weight(1f).height(48.dp), enabled = input.available) {
                        Sym(if (mine) R.drawable.ms_undo else R.drawable.ms_pan_tool, 18.dp, tint = MaterialTheme.colorScheme.onPrimary)
                        Text(if (mine) "Disable input" else "Enable input", Modifier.padding(start = 8.dp))
                    }
                    FilledTonalButton({ full = true }, Modifier.height(48.dp)) { Sym(R.drawable.ms_open_in_full, 18.dp, tint = MaterialTheme.colorScheme.onSecondaryContainer) }
                }
            }
        }
    }
    if (full) FullScreen(store, c.id) { full = false }
}

@Composable
internal fun ScreenDisplayMenu(store: Store, cid: String, full: Boolean = false) {
    val feed = store.screens.feed(cid)
    if (feed.displays.isEmpty()) return
    var menu by remember(cid) { mutableStateOf(false) }
    Box {
        TextButton({ menu = true }) {
            Text("Choose display", color = if (full) androidx.compose.ui.graphics.Color.White else MaterialTheme.colorScheme.primary)
        }
        DropdownMenu(menu, { menu = false }) {
            feed.displays.forEach { display ->
                DropdownMenuItem(
                    text = { Text("Display ${display.number}") },
                    onClick = {
                        menu = false
                        feed.selectDisplay(display.id)
                    },
                    enabled = !display.selected,
                    trailingIcon = { if (display.selected) Sym(R.drawable.ms_check, 18.dp) }
                )
            }
        }
    }
}

// MARK: history

private fun LazyListScope.historyTab(store: Store, c: Computer) {
    val all = store.commits[c.id] ?: emptyList()
    if (all.isEmpty()) item { Empty(R.drawable.ms_history, "No versions yet", "Every time an Agent finishes, a version is saved here.") }
    all.map { it.day }.distinct().forEach { day ->
        item(key = "d$day") { GroupHeader(day) }
        items(all.filter { it.day == day }, key = { it.id }) { k -> CommitItem(store, k) { store.push(Route.CommitR(c.id, k.id)) } }
    }
}

@Composable
private fun CommitItem(store: Store, k: Commit, onClick: () -> Unit) {
    ListItem(
        leadingContent = { Author(k.a, 28.dp, store.userName) },
        headlineContent = { Text(k.msg, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        supportingContent = { Text("${k.tm} · ${k.files.size} file${if (k.files.size == 1) "" else "s"}") },
        trailingContent = { Counts(k.files.sumOf { it.add }, k.files.sumOf { it.del }) },
        modifier = Modifier.clickable(onClick = onClick),
    )
}

private fun LazyListScope.changesTab(store: Store, c: Computer) {
    val ch = store.changes[c.id] ?: emptyList()
    item { GroupHeader("Not saved yet") }
    if (ch.isEmpty()) item { Hint("Nothing changed since the last save") }
    items(ch, key = { it.path }) { f -> ChangeItem(f) { store.push(Route.DiffR(c.id, null, f.path)) } }
    item { Hint("On your own computer, PuppyOne shows what Agents changed in git. Save them from PuppyOne on ${c.name}.") }
}

@Composable
fun ChangeItem(f: FileChange, onClick: () -> Unit) {
    val tint = when (f.st) { "A" -> Green; "D" -> Red; else -> Orange }
    ListItem(
        leadingContent = {
            Box(Modifier.size(24.dp).background(tint.copy(alpha = 0.14f), RoundedCornerShape(6.dp)), contentAlignment = Alignment.Center) {
                Text(f.st, color = tint, fontWeight = FontWeight.Bold, fontSize = 12.sp, fontFamily = FontFamily.Monospace)
            }
        },
        headlineContent = { Text(f.path.substringAfterLast('/'), maxLines = 1, overflow = TextOverflow.Ellipsis) },
        supportingContent = if (f.path.contains('/')) ({ Text(f.path.substringBeforeLast('/')) }) else null,
        trailingContent = { Counts(f.add, f.del) },
        modifier = Modifier.clickable(onClick = onClick),
    )
}

/** One saved version: which chat made it, what it touched, and a way back. */
@Composable
fun CommitScreen(store: Store, cid: String, id: String) {
    val k = store.commits[cid]?.firstOrNull { it.id == id } ?: return
    var confirm by remember { mutableStateOf(false) }
    Scaffold(topBar = { BackBar(store, { TwoLine(k.msg, "${k.day} ${k.tm}") }) }) { pad ->
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = pad.calculateTopPadding(), bottom = 32.dp)) {
            item {
                Row(Modifier.padding(16.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Author(k.a, 24.dp, store.userName)
                    Text("${Agent.entries.firstOrNull { it.key == k.a }?.label ?: "You"} · ${k.day} ${k.tm}", color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            k.chat?.let { chatId -> store.chat(chatId) }?.let { ch ->
                item {
                    ListItem(leadingContent = { AgentMark(ch.agent, 24.dp) }, headlineContent = { Text(ch.t, maxLines = 1) },
                        supportingContent = { Text("The chat that made it") }, modifier = Modifier.clickable { store.push(Route.ChatR(ch.id)) })
                }
            }
            item { GroupHeader("${k.files.size} changed") }
            items(k.files, key = { it.path }) { f -> ChangeItem(f) { store.push(Route.DiffR(cid, id, f.path)) } }
            item {
                OutlinedButton({ confirm = true }, Modifier.padding(16.dp).fillMaxWidth().height(48.dp)) {
                    Sym(R.drawable.ms_restart_alt, 18.dp, tint = MaterialTheme.colorScheme.primary); Text("Go back to before this", Modifier.padding(start = 8.dp))
                }
            }
        }
    }
    if (confirm) ConfirmDialog("Go back to before “${k.msg}”?", "This saves a new version that undoes it. Nothing is lost.", "Go back", { confirm = false }) {
        store.restore(cid, id); store.pop()
    }
}

@Composable
fun DiffScreen(store: Store, cid: String, commit: String?, path: String) {
    val f = (commit?.let { c -> store.commits[cid]?.firstOrNull { it.id == c }?.files } ?: store.changes[cid] ?: emptyList()).firstOrNull { it.path == path }
    val lines = store.diff(path, f?.add ?: 3, f?.del ?: 1)
    Scaffold(topBar = { BackBar(store, { TwoLine(path.substringAfterLast('/'), path) }) { Box(Modifier.padding(end = 16.dp)) { Counts(f?.add ?: 0, f?.del ?: 0) } } }) { pad ->
        SelectionContainer {
            Column(Modifier.padding(top = pad.calculateTopPadding()).fillMaxSize().verticalScroll(rememberScrollState()).horizontalScroll(rememberScrollState()).padding(vertical = 12.dp)) {
                lines.forEach { l ->
                    val tint = when (l.kind) { "+" -> Green; "-" -> Red; else -> null }
                    Text(if (l.kind == "@") l.text else "${l.kind} ${l.text}", fontFamily = FontFamily.Monospace, fontSize = 13.sp, softWrap = false,
                        color = if (l.kind == "@") MaterialTheme.colorScheme.onSurfaceVariant else tint ?: MaterialTheme.colorScheme.onSurface,
                        modifier = Modifier.background(tint?.copy(alpha = 0.1f) ?: Color.Transparent).padding(horizontal = 16.dp, vertical = 2.dp))
                }
            }
        }
    }
}

// MARK: settings

@Composable
private fun SettingsTab(store: Store, c: Computer, rename: () -> Unit, look: () -> Unit, restart: () -> Unit, delete: () -> Unit) {
    Column {
        ListItem(headlineContent = { Text("Name") }, supportingContent = { Text(c.name) }, modifier = Modifier.clickable(onClick = rename))
        ListItem(headlineContent = { Text("Look") }, trailingContent = { ComputerMark(c, 28.dp) }, modifier = Modifier.clickable(onClick = look))
        HorizontalDivider()
        if (c.isCloud) {
            ListItem(headlineContent = { Text("Size") }, supportingContent = { Text(c.size ?: "") })
            ListItem(headlineContent = { Text("Region") }, supportingContent = { Text(c.region ?: "") })
            var pick by remember { mutableStateOf(false) }
            Box {
                ListItem(headlineContent = { Text("Sleep after") }, supportingContent = { Text(c.sleepAfter) }, modifier = Modifier.clickable { pick = true })
                DropdownMenu(pick, { pick = false }) {
                    listOf("15 minutes", "1 hour", "4 hours", "Never").forEach { v -> DropdownMenuItem({ Text(v) }, { store.setSleepAfter(c.id, v); pick = false }) }
                }
            }
            Hint("It sleeps when no Agent has worked on it for this long. Sending a message wakes it.")
            HorizontalDivider()
            ListItem(headlineContent = { Text("Status") }, supportingContent = { Text(c.statusText) }, leadingContent = { StatusDot(c.status) },
                trailingContent = {
                    if (c.status == Status.ASLEEP) TextButton({ store.wake(c.id) }) { Text("Wake") }
                    else TextButton({ store.sleep(c.id) }, enabled = c.status.isUp) { Text("Sleep now") }
                })
            ListItem(headlineContent = { Text("Restart") }, leadingContent = { Sym(R.drawable.ms_restart_alt) },
                modifier = Modifier.clickable(enabled = c.status.isUp, onClick = restart))
            ListItem(headlineContent = { Text("Delete computer", color = MaterialTheme.colorScheme.error) },
                leadingContent = { Sym(R.drawable.ms_delete, tint = MaterialTheme.colorScheme.error) }, modifier = Modifier.clickable(onClick = delete))
        } else {
            ListItem(headlineContent = { Text("System") }, supportingContent = { Text(c.hw ?: "") })
            ListItem(headlineContent = { Text("Status") }, supportingContent = { Text(c.statusText) })
            Hint("Your own computer. Agents work on it while PuppyOne is open there.")
            ListItem(headlineContent = { Text("Remove from PuppyOne", color = MaterialTheme.colorScheme.error) },
                leadingContent = { Sym(R.drawable.ms_delete, tint = MaterialTheme.colorScheme.error) }, modifier = Modifier.clickable(onClick = delete))
        }
    }
}

/** Shape and colour: twelve computers, twelve quiet colours. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun LookSheet(store: Store, c: Computer, dismiss: () -> Unit) {
    var shape by remember { mutableStateOf(c.shape) }
    var color by remember { mutableStateOf(c.color) }
    ModalBottomSheet(dismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.padding(horizontal = 24.dp).padding(bottom = 24.dp)) {
            LookPicker(store, shape, color, { shape = it }, { color = it })
            Row(Modifier.fillMaxWidth().padding(top = 16.dp), horizontalArrangement = Arrangement.End) {
                TextButton(dismiss) { Text("Cancel") }
                Button({ store.setLook(c.id, shape, color); dismiss() }) { Text("Done") }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun LookPicker(store: Store, shape: String, color: String, onShape: (String) -> Unit, onColor: (String) -> Unit, enabled: Boolean = true, choices: List<String> = store.shapeOrder) {
    Column(horizontalAlignment = Alignment.CenterHorizontally, modifier = Modifier.fillMaxWidth()) {
        Mark(shape, color, 72.dp)
        Text(store.shapes[shape]?.nick ?: "", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 6.dp))
        FlowRow(Modifier.fillMaxWidth().padding(top = 18.dp), maxItemsInEachRow = 6, horizontalArrangement = Arrangement.SpaceBetween,
            verticalArrangement = Arrangement.spacedBy(8.dp)) {
            choices.forEach { s ->
                Box(Modifier.size(50.dp).clip(RoundedCornerShape(12.dp)).background(if (s == shape) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent)
                    .clickable(enabled = enabled) { onShape(s) }, contentAlignment = Alignment.Center) { Mark(s, color, 34.dp) }
            }
        }
        FlowRow(Modifier.fillMaxWidth().padding(top = 18.dp), maxItemsInEachRow = 6, horizontalArrangement = Arrangement.SpaceBetween,
            verticalArrangement = Arrangement.spacedBy(12.dp)) {
            store.quietColors.forEach { h ->
                Box(Modifier.size(44.dp).clickable(enabled = enabled) { onColor(h) }, contentAlignment = Alignment.Center) {
                    if (h == color) Box(Modifier.size(42.dp).border(2.dp, col(h), CircleShape))
                    Box(Modifier.size(34.dp).background(col(h), CircleShape))
                }
            }
        }
    }
}
