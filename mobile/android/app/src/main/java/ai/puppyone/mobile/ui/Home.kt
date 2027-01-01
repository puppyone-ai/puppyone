package ai.puppyone.mobile.ui

import ai.puppyone.mobile.R
import ai.puppyone.mobile.model.Chat
import ai.puppyone.mobile.model.ChatState
import ai.puppyone.mobile.model.Computer
import ai.puppyone.mobile.model.FileNode
import ai.puppyone.mobile.model.Route
import ai.puppyone.mobile.model.Status
import ai.puppyone.mobile.model.Store
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import uniffi.po_mobile.AccountState
import uniffi.po_mobile.LoadState

/** The app's root: sign-in, or the stack that starts at the list of computers and their chats. */
@Composable
fun App(store: Store) {
    if (store.account?.state == AccountState.RESTORING) {
        Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surface), contentAlignment = Alignment.Center) { Spinner(32.dp) }
        return
    }
    if (!store.signedIn) { Welcome(store); return }
    val top = store.stack.lastOrNull()
    BackHandler(enabled = top != null) {
        if (store.screenExpanded) store.screenExpanded = false else store.pop()
    }
    Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surface)) {
        AnimatedContent(
            targetState = top to store.stack.size,
            transitionSpec = {
                val forward = targetState.second >= initialState.second
                (slideInHorizontally(tween(260)) { if (forward) it / 4 else -it / 4 } + fadeIn(tween(200))) togetherWith
                    (slideOutHorizontally(tween(260)) { if (forward) -it / 4 else it / 4 } + fadeOut(tween(160)))
            },
            label = "stack",
        ) { (route, _) ->
            when (route) {
                null -> Home(store)
                is Route.ChatR -> ChatScreen(store, route.id)
                is Route.ComputerR -> ComputerScreen(store, route.cid)
                is Route.FolderR -> if (store.capabilities.localContent) FolderScreen(store, route.cid, route.path) else CoreFolderScreen(store, route.cid, route.path)
                is Route.FileR -> if (store.capabilities.localContent) FileScreen(store, route.cid, route.path) else CoreFileScreen(store, route.cid, route.path)
                is Route.CommitR -> if (store.capabilities.localContent) CommitScreen(store, route.cid, route.id) else CoreVersionScreen(store, route.cid, route.id)
                is Route.DiffR -> DiffScreen(store, route.cid, route.commit, route.path)
                is Route.TerminalR -> TerminalScreen(store, route.cid, route.folder)
                is Route.NewChatR -> NewChatScreen(store, route)
                Route.Computers -> ComputersScreen(store)
                is Route.NewComputer -> NewComputerScreen(store, route)
                Route.UseOwnComputer -> UseOwnComputerScreen(store)
                Route.Settings -> SettingsScreen(store)
            }
        }
        // The cloud computer's screen, grown out of the camera hole while its chat is open.
        CameraScreen(store)
    }
}

@Composable
fun Home(store: Store) {
    var query by rememberSaveable { mutableStateOf("") }
    Scaffold(
        floatingActionButton = {
            ExtendedFloatingActionButton(
                onClick = { store.push(Route.NewChatR()) },
                icon = { Sym(R.drawable.ms_edit_square, tint = MaterialTheme.colorScheme.onPrimaryContainer) },
                text = { Text("New chat") },
            )
        },
    ) { pad ->
        Column(Modifier.fillMaxSize().padding(top = pad.calculateTopPadding())) {
            SearchPill(query, { query = it }, onAvatar = { store.push(Route.Settings) }, name = store.userName)
            store.personalIssue?.let { issue ->
                OutlinedButton({
                    if (issue.retryable) store.reload() else store.push(Route.Settings)
                }) { Text(issue.message) }
            }
            val load = store.loadState
            PullToRefreshBox(isRefreshing = load is LoadState.Loading && store.computers.isNotEmpty(), onRefresh = { store.reload() }) {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = androidx.compose.foundation.layout.PaddingValues(bottom = 96.dp)) {
                when {
                    query.isNotEmpty() -> searchResults(store, query)
                    store.computers.isEmpty() && load is LoadState.Failed -> item {
                        Column(Modifier.fillMaxWidth().padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text("Couldn’t load your computers", style = MaterialTheme.typography.titleMedium)
                            Text(load.message, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 4)
                            OutlinedButton({ store.reload() }) { Text("Try again") }
                        }
                    }
                    store.computers.isEmpty() && store.capabilities.remoteContent && load !is LoadState.Ready -> item {
                        Box(Modifier.fillMaxWidth().padding(top = 80.dp), contentAlignment = Alignment.Center) { Spinner(28.dp) }
                    }
                    store.computers.isEmpty() -> item { EmptyComputers(store) }
                    else -> for (c in store.computers) {
                        item(key = "h" + c.id) { ComputerSub(store, c) }
                        if (c.id !in store.folded) items(store.chatsOn(c.id), key = { it.id }) { ch ->
                            ChatItem(store, ch, dim = c.status == Status.OFFLINE)
                        }
                    }
                }
                if (query.isEmpty() && store.computers.isNotEmpty()) item {
                    Row(Modifier.fillMaxWidth().clickable { store.push(Route.Computers) }.padding(horizontal = 16.dp, vertical = 16.dp),
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                        Sym(R.drawable.ms_add)
                        Text("Add a computer", color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
            }
        }
    }
}

@Composable
private fun SearchPill(query: String, onChange: (String) -> Unit, onAvatar: () -> Unit, name: String) {
    Surface(
        shape = RoundedCornerShape(28.dp), color = MaterialTheme.colorScheme.surfaceContainerHigh,
        modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp).fillMaxWidth().height(56.dp),
    ) {
        Row(Modifier.padding(start = 16.dp, end = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Sym(R.drawable.ms_search, tint = MaterialTheme.colorScheme.onSurface)
            Box(Modifier.weight(1f).padding(horizontal = 16.dp)) {
                if (query.isEmpty()) Text("Search chats", color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyLarge)
                BasicTextField(query, onChange, singleLine = true, textStyle = MaterialTheme.typography.bodyLarge.copy(color = MaterialTheme.colorScheme.onSurface),
                    cursorBrush = SolidColor(MaterialTheme.colorScheme.primary), modifier = Modifier.fillMaxWidth())
            }
            if (query.isNotEmpty()) Box(Modifier.size(40.dp).clip(RoundedCornerShape(20.dp)).clickable { onChange("") }, contentAlignment = Alignment.Center) {
                Sym(R.drawable.ms_close)
            } else Box(Modifier.clip(RoundedCornerShape(16.dp)).clickable(onClick = onAvatar)) { Avatar(name, 32.dp) }
        }
    }
}

@Composable
private fun ComputerSub(store: Store, c: Computer) {
    val folded = c.id in store.folded
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(start = 16.dp, end = 12.dp, top = 12.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Row(Modifier.weight(1f).clip(RoundedCornerShape(8.dp)).clickable { store.push(Route.ComputerR(c.id)) },
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            ComputerMark(c, 24.dp, store.isBusy(c.id), store.shapes)
            if (store.loadingSessions[c.id] == true) Spinner(14.dp)
            Text(c.name, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
        }
        Row(Modifier.clip(RoundedCornerShape(16.dp)).clickable { if (folded) store.folded.remove(c.id) else store.folded.add(c.id) }.padding(6.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            val note = sideNote(c)
            if (folded) Text("${store.chatsOn(c.id).size}", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            else if (note != null) Text(note, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Sym(R.drawable.ms_expand_more, 20.dp, modifier = Modifier.rotate(if (folded) 0f else 180f))
        }
    }
}

fun sideNote(c: Computer): String? = c.computeIssue ?: when (c.status) {
    Status.ASLEEP, Status.OFFLINE, Status.WAKING, Status.RESTARTING, Status.CREATING,
    Status.NOT_CREATED, Status.PAUSING, Status.RETAINED -> c.status.label
    else -> null
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ChatItem(store: Store, ch: Chat, dim: Boolean = false) {
    var menu by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf(false) }
    Box {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 56.dp)
                .combinedClickable(onClick = { store.push(Route.ChatR(ch.id)) }, onLongClick = { if (store.capabilities.chatEditing) menu = true })
                .padding(start = 16.dp, end = 24.dp, top = 8.dp, bottom = 8.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Box(Modifier.alpha(if (dim) 0.5f else 1f)) { AgentMark(ch.agent, 24.dp, MarkRole.Navigation) }
            Text(ch.t, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f),
                color = if (dim) MaterialTheme.colorScheme.onSurface.copy(alpha = 0.38f) else MaterialTheme.colorScheme.onSurface)
            when (ch.st) {
                ChatState.WORKING -> Spinner()
                ChatState.APPROVAL -> Text("Needs you", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onPrimaryContainer,
                    modifier = Modifier.background(MaterialTheme.colorScheme.primaryContainer, RoundedCornerShape(8.dp)).padding(horizontal = 8.dp, vertical = 3.dp))
                ChatState.QUEUED -> Text("Waiting", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                else -> Text(ch.tm, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        DropdownMenu(menu, { menu = false }) {
            DropdownMenuItem({ Text("Rename") }, { menu = false; renaming = true }, leadingIcon = { Sym(R.drawable.ms_drive_file_rename_outline) })
            DropdownMenuItem({ Text("Delete") }, { menu = false; deleting = true }, leadingIcon = { Sym(R.drawable.ms_delete) })
        }
    }
    if (renaming) RenameDialog("Rename chat", ch.t, { renaming = false }) { store.renameChat(ch.id, it) }
    if (deleting) ConfirmDialog("Delete this chat?", "Its messages are deleted. Files the Agent changed stay.", "Delete", { deleting = false }) { store.deleteChat(ch.id) }
}

@Composable
fun RenameDialog(title: String, initial: String, dismiss: () -> Unit, done: (String) -> Unit) {
    var v by remember { mutableStateOf(initial) }
    AlertDialog(
        onDismissRequest = dismiss, title = { Text(title) },
        text = { OutlinedTextField(v, { v = it }, singleLine = true, modifier = Modifier.fillMaxWidth()) },
        confirmButton = { TextButton({ done(v); dismiss() }) { Text("Rename") } },
        dismissButton = { TextButton(dismiss) { Text("Cancel") } },
    )
}

@Composable
fun ConfirmDialog(title: String, body: String, action: String, dismiss: () -> Unit, done: () -> Unit) {
    AlertDialog(
        onDismissRequest = dismiss, title = { Text(title) }, text = { Text(body) },
        confirmButton = { TextButton({ done(); dismiss() }) { Text(action) } },
        dismissButton = { TextButton(dismiss) { Text("Cancel") } },
    )
}

/** Chats and files, in two groups. */
private fun androidx.compose.foundation.lazy.LazyListScope.searchResults(store: Store, query: String) {
    val q = query.lowercase()
    val chats = store.chats.filter { ch -> ch.t.lowercase().contains(q) || ch.turns.any { it.u.lowercase().contains(q) } }
    data class Hit(val cid: String, val path: List<String>, val node: FileNode)
    fun flatten(cid: String, nodes: List<FileNode>, base: List<String>): List<Hit> =
        nodes.flatMap { n -> listOf(Hit(cid, base + n.n, n)) + flatten(cid, n.kids ?: emptyList(), base + n.n) }
    val files = store.computers.flatMap { c -> flatten(c.id, store.rootFolders(c.id), emptyList()).filter { it.node.n.lowercase().contains(q) } }
    item { GroupHeader("Chats") }
    if (chats.isEmpty()) item { Hint("No chats") }
    items(chats, key = { "s" + it.id }) { ChatItem(store, it) }
    item { GroupHeader("Files") }
    if (files.isEmpty()) item { Hint("No files") }
    items(files, key = { it.cid + it.path.joinToString("/") }) { f ->
        Row(Modifier.fillMaxWidth().clickable { store.push(if (f.node.isFolder) Route.FolderR(f.cid, f.path) else Route.FileR(f.cid, f.path)) }
            .padding(horizontal = 16.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            FileIcon(f.node)
            Column {
                Text(f.node.n, style = MaterialTheme.typography.bodyLarge)
                Text("${store.computer(f.cid)?.name ?: ""} · ${f.path.dropLast(1).joinToString("/")}", style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

@Composable
fun GroupHeader(t: String) =
    Text(t, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary, modifier = Modifier.padding(start = 16.dp, top = 20.dp, bottom = 8.dp))

@Composable
fun Hint(t: String) =
    Text(t, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp))

@Composable
private fun EmptyComputers(store: Store) {
    Column(Modifier.fillMaxWidth().padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Spacer(Modifier.height(32.dp))
        Text("Where should your Agents work?", style = MaterialTheme.typography.titleLarge)
        Text("Pick one. You can add more later.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        Spacer(Modifier.height(16.dp))
        if (store.capabilities.provisioning) Button({ store.push(Route.NewComputer()) }, Modifier.fillMaxWidth()) { Text("A new cloud computer") }
        if (store.capabilities.ownComputerSetup) OutlinedButton({ store.push(Route.UseOwnComputer) }, Modifier.fillMaxWidth()) { Text("Your own computer") }
    }
}

/** First launch: one way in. The sign-in page itself offers Google, GitHub, Apple and email, as on desktop. */
@Composable
fun Welcome(store: Store) {
    val state = store.account?.state
    Column(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surface).systemBarsPadding().padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Spacer(Modifier.weight(1f))
        Image(painterResource(R.mipmap.ic_launcher_foreground), null, Modifier.size(120.dp))
        Text("PuppyOne", style = MaterialTheme.typography.headlineLarge, fontWeight = FontWeight.Medium)
        Text("Your Agents, on all your computers", color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 8.dp))
        Spacer(Modifier.weight(1f))
        (store.startError ?: store.account?.error)?.let {
            Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(bottom = 12.dp))
        }
        if (state == AccountState.SIGNING_IN) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Spinner(18.dp); Text("Finish signing in on the page that opened", color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Spacer(Modifier.height(12.dp))
            OutlinedButton({ store.cancelSignIn() }, Modifier.fillMaxWidth().height(48.dp)) { Text("Cancel") }
        } else {
            Button({ store.signIn() }, Modifier.fillMaxWidth().height(48.dp), enabled = store.startError == null && state != AccountState.BLOCKED) { Text("Sign in") }
        }
        Text("By continuing you agree to the Terms and Privacy Policy.", style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 16.dp, bottom = 24.dp))
    }
}
