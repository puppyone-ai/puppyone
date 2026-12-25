package ai.puppyone.mobile.ui

import ai.puppyone.mobile.model.listEntries
import ai.puppyone.mobile.model.readEntry

// A computer's files and saved versions through the shared core, read the way desktop reads them:
// files live from its Cloud Workspace (opening them may wake it), saved versions from the Control Plane.

import ai.puppyone.mobile.R
import ai.puppyone.mobile.model.Agent
import ai.puppyone.mobile.model.Computer
import uniffi.po_mobile.parseMarkdown
import ai.puppyone.mobile.model.Route
import ai.puppyone.mobile.model.Store
import ai.puppyone.mobile.model.parseTime
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.pdf.PdfRenderer
import android.os.ParcelFileDescriptor
import android.text.format.DateUtils
import android.webkit.WebView
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.po_mobile.ChangeKind
import uniffi.po_mobile.ChangedFile
import uniffi.po_mobile.FileContent
import uniffi.po_mobile.FileEntry
import uniffi.po_mobile.FilesState
import uniffi.po_mobile.MobileException
import uniffi.po_mobile.VersionInfo
import uniffi.po_mobile.VersionList

/** The core's reason, else the exception's. */
fun Throwable.text(): String = (this as? MobileException.Failed)?.reason ?: message ?: "Something went wrong"

/** Folder, then kind, as the format registry names it. */
fun kindIcon(kind: String): Int = when (kind) {
    "folder" -> R.drawable.ms_folder_filled
    "html" -> R.drawable.ms_public
    "code" -> R.drawable.ms_code
    "spreadsheet" -> R.drawable.ms_table
    "image" -> R.drawable.ms_image
    else -> R.drawable.ms_description
}

private fun parts(path: String) = path.split('/').filter { it.isNotEmpty() }

@Composable
fun EntryItem(e: FileEntry, modifier: Modifier = Modifier, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(onClick = onClick).then(modifier).heightIn(min = 52.dp).padding(start = 16.dp, end = 24.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
        Sym(kindIcon(e.kind), 22.dp)
        Text(e.name, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
        val side = if (e.folder) (if (e.empty == true) "Empty" else "") else e.sizeText
        Text(side, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun Loading(min: Dp = 160.dp) =
    Box(Modifier.fillMaxWidth().heightIn(min = min), contentAlignment = Alignment.Center) { CircularProgressIndicator() }

/** Opening the computer's files: desktop's stage line, its failure and a retry. */
@Composable
private fun OpeningState(store: Store, cid: String) {
    when (val s = store.filesState[cid] ?: FilesState.Closed) {
        is FilesState.Failed -> Empty(R.drawable.ms_error, "Couldn’t open files", s.message) {
            Button({ store.openFiles(cid, again = true) }) { Text("Try again") }
        }
        is FilesState.Opening -> Column(Modifier.fillMaxWidth().heightIn(min = 160.dp), horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically)) {
            CircularProgressIndicator()
            Text(s.stage, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        else -> Loading()
    }
}

/** Opens the files when they're closed; runs [load] whenever they're open. */
@Composable
private fun FilesReady(store: Store, cid: String, load: suspend () -> Unit) {
    val state = store.filesState[cid] ?: FilesState.Closed
    LaunchedEffect(cid, state) {
        when (state) {
            FilesState.Ready -> load()
            FilesState.Closed -> store.openFiles(cid)
            else -> {}
        }
    }
}

/** The Files tab: the computer's top level; its folders open in place. */
@Composable
fun CoreFilesTab(store: Store, c: Computer) {
    var root by remember(c.id) { mutableStateOf<List<FileEntry>?>(null) }
    var error by remember(c.id) { mutableStateOf<String?>(null) }
    val kids = remember(c.id) { mutableStateMapOf<String, List<FileEntry>>() }
    val opened = remember(c.id) { mutableStateMapOf<String, Boolean>() }
    val scope = rememberCoroutineScope()
    suspend fun loadKids(path: String) { runCatching { store.listEntries(c.id, path) }.onSuccess { kids[path] = it }.onFailure { error = it.message } }
    suspend fun load() {
        try {
            val rows = store.listEntries(c.id, "")
            root = rows; error = null
            if (opened.isEmpty()) {
                val entry = if (c.personal) c.entryFolder else rows.firstOrNull { it.folder }?.path
                if (entry != null && rows.any { it.folder && it.path == entry }) opened[entry] = true
            }
            opened.filterValues { it }.keys.forEach { loadKids(it) }
        } catch (e: Exception) { error = e.text() }
    }
    FilesReady(store, c.id) { load() }
    val state = store.filesState[c.id] ?: FilesState.Closed
    Column {
        when {
            state != FilesState.Ready -> OpeningState(store, c.id)
            root != null -> {
                val rows = root!!
                if (rows.isEmpty() && c.personal) Empty(R.drawable.ms_folder_filled, "No folders shared", "Share a folder on ${c.name} to browse files here.")
                else if (rows.isEmpty()) Empty(R.drawable.ms_folder_filled, "No files yet", "Files Agents make on ${c.name} show here.")
                rows.forEach { e ->
                    if (e.folder) {
                        val open = opened[e.path] == true
                        Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).clickable {
                            opened[e.path] = !open
                            if (!open && kids[e.path] == null) scope.launch { loadKids(e.path) }
                        }.padding(start = 16.dp, end = 24.dp, top = 8.dp, bottom = 8.dp),
                            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                            Sym(R.drawable.ms_folder_filled)
                            Column(Modifier.weight(1f)) {
                                Text(e.name, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                kids[e.path]?.let { k ->
                                    Text("${k.size} item${if (k.size == 1) "" else "s"}", style = MaterialTheme.typography.bodyMedium,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant)
                                }
                            }
                            Sym(R.drawable.ms_expand_more, modifier = Modifier.rotate(if (open) 180f else 0f))
                        }
                        if (open) {
                            val k = kids[e.path]
                            if (k == null) Loading(48.dp)
                            else k.forEach { n ->
                                EntryItem(n, Modifier.padding(start = 40.dp)) {
                                    store.push(if (n.folder) Route.FolderR(c.id, parts(n.path)) else Route.FileR(c.id, parts(n.path)))
                                }
                            }
                        }
                    } else {
                        EntryItem(e) { store.push(Route.FileR(c.id, parts(e.path))) }
                    }
                }
            }
            error != null -> Empty(R.drawable.ms_error, "Couldn’t read files", error!!) {
                Button({ scope.launch { load() } }) { Text("Try again") }
            }
            else -> Loading()
        }
    }
}

/** A folder anywhere below the top level. */
@Composable
fun CoreFolderScreen(store: Store, cid: String, path: List<String>) {
    var rows by remember(cid, path) { mutableStateOf<List<FileEntry>?>(null) }
    var error by remember(cid, path) { mutableStateOf<String?>(null) }
    FilesReady(store, cid) {
        try { rows = store.listEntries(cid, path.joinToString("/")); error = null } catch (e: Exception) { error = e.text() }
    }
    val state = store.filesState[cid] ?: FilesState.Closed
    Scaffold(
        topBar = { BackBar(store, { TwoLine(path.lastOrNull() ?: "", store.computer(cid)?.name ?: "") }) },
        floatingActionButton = {
            if (path.size == 1 && store.computer(cid)?.personal == true && store.computer(cid)?.canSend(path.first()) == true)
                ExtendedFloatingActionButton(onClick = { store.push(Route.NewChatR(cid, path.first())) },
                icon = { Sym(R.drawable.ms_edit_square, tint = MaterialTheme.colorScheme.onPrimaryContainer) }, text = { Text("New chat here") })
        },
    ) { pad ->
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = pad.calculateTopPadding(), bottom = 96.dp)) {
            when {
                state != FilesState.Ready -> item { OpeningState(store, cid) }
                rows != null -> {
                    if (rows!!.isEmpty()) item { Empty(R.drawable.ms_folder_filled, "Empty folder", "Ask an Agent to make something here.") }
                    items(rows!!, key = { it.path }) { k ->
                        EntryItem(k) { store.push(if (k.folder) Route.FolderR(cid, parts(k.path)) else Route.FileR(cid, parts(k.path))) }
                    }
                }
                error != null -> item { Empty(R.drawable.ms_error, "Couldn’t read this folder", error!!) }
                else -> item { Loading() }
            }
        }
    }
}

/** A file: Markdown reads, web pages render, images and PDFs show, code shows its lines. */
@Composable
fun CoreFileScreen(store: Store, cid: String, path: List<String>) {
    var content by remember(cid, path) { mutableStateOf<FileContent?>(null) }
    var error by remember(cid, path) { mutableStateOf<String?>(null) }
    FilesReady(store, cid) {
        try { content = store.readEntry(cid, path); error = null } catch (e: Exception) { error = e.text() }
    }
    val state = store.filesState[cid] ?: FilesState.Closed
    val ctx = LocalContext.current
    var menu by remember { mutableStateOf(false) }
    val name = path.lastOrNull() ?: ""
    val grant = path.firstOrNull()?.takeIf { store.computer(cid)?.personal == true }
    val relative = path.drop(if (grant != null) 1 else 0).joinToString("/")
    val ask = { store.push(Route.NewChatR(cid, grant, "看一下 $relative：")) }
    Scaffold(topBar = {
        BackBar(store, { TwoLine(name, store.computer(cid)?.name ?: "") }) {
            Box {
                IconButton({ menu = true }) { Sym(R.drawable.ms_more_vert) }
                DropdownMenu(menu, { menu = false }) {
                    DropdownMenuItem({ Text("Ask about this file") }, { menu = false; ask() }, leadingIcon = { Sym(R.drawable.ms_edit_square) })
                    (content as? FileContent.Text)?.let { t ->
                        DropdownMenuItem({ Text("Share") }, {
                            menu = false
                            ctx.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, t.text), null))
                        }, leadingIcon = { Sym(R.drawable.ms_link) })
                    }
                    if (path.size > 1) DropdownMenuItem({ Text("Show in folder") }, { menu = false; store.push(Route.FolderR(cid, path.dropLast(1))) },
                        leadingIcon = { Sym(R.drawable.ms_folder_filled) })
                }
            }
        }
    }) { pad ->
        Box(Modifier.padding(top = pad.calculateTopPadding()).fillMaxSize()) {
            val c = content
            when {
                state != FilesState.Ready -> OpeningState(store, cid)
                c is FileContent.Text -> when (c.kind) {
                    "markdown" -> SelectionContainer {
                        val blocks = remember(c.text) { parseMarkdown(c.text) }
                        MarkdownBlocksView(blocks, Modifier.verticalScroll(rememberScrollState()).padding(20.dp).navigationBarsPadding())
                    }
                    "html" -> AndroidView({ WebView(it).apply { setBackgroundColor(0); loadDataWithBaseURL(null, c.text, "text/html", "utf-8", null) } },
                        Modifier.fillMaxSize().navigationBarsPadding())
                    else -> CodeLines(c.text)
                }
                c is FileContent.Bytes && c.kind == "pdf" -> PdfPages(c.bytes)
                c is FileContent.Bytes -> {
                    val bitmap = remember(c) { BitmapFactory.decodeByteArray(c.bytes, 0, c.bytes.size) }
                    if (bitmap != null) Image(bitmap.asImageBitmap(), name, Modifier.fillMaxSize().padding(16.dp), contentScale = ContentScale.Fit)
                    else NoPreview(c.kind, name, ask)
                }
                c is FileContent.NoPreview -> NoPreview(c.kind, name, ask)
                error != null -> Empty(R.drawable.ms_error, "Couldn’t open this file", error!!)
                else -> Loading()
            }
        }
    }
}

@Composable
private fun NoPreview(kind: String, name: String, ask: () -> Unit) =
    Empty(kindIcon(kind), name, "No preview on the phone. Ask an Agent about it.") { Button(ask) { Text("Ask about this file") } }

/** Code and plain text, numbered; long files draw lazily. */
@Composable
private fun CodeLines(text: String) {
    val lines = remember(text) { text.split("\n") }
    val width = (lines.size.toString().length * 9 + 6).dp
    val h = rememberScrollState()
    SelectionContainer {
        LazyColumn(Modifier.fillMaxSize().horizontalScroll(h), contentPadding = PaddingValues(16.dp)) {
            itemsIndexed(lines) { i, l ->
                Row {
                    Text("${i + 1}", fontFamily = FontFamily.Monospace, fontSize = 13.sp, color = MaterialTheme.colorScheme.outline,
                        modifier = Modifier.width(width), textAlign = TextAlign.End)
                    Spacer(Modifier.width(14.dp))
                    Text(l.ifEmpty { " " }, fontFamily = FontFamily.Monospace, fontSize = 13.sp, lineHeight = 20.sp, softWrap = false)
                }
            }
        }
    }
}

/** A PDF's pages, drawn by the system's renderer at the screen's width. */
@Composable
private fun PdfPages(bytes: ByteArray) {
    val ctx = LocalContext.current
    var pages by remember(bytes) { mutableStateOf<List<Bitmap>?>(null) }
    LaunchedEffect(bytes) {
        pages = withContext(Dispatchers.IO) {
            runCatching {
                val file = File.createTempFile("preview", ".pdf", ctx.cacheDir).apply { writeBytes(bytes); deleteOnExit() }
                ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY).use { fd ->
                    PdfRenderer(fd).use { r ->
                        val width = ctx.resources.displayMetrics.widthPixels
                        (0 until minOf(r.pageCount, 30)).map { i ->
                            r.openPage(i).use { p ->
                                val bmp = Bitmap.createBitmap(width, width * p.height / p.width, Bitmap.Config.ARGB_8888)
                                bmp.eraseColor(android.graphics.Color.WHITE)
                                p.render(bmp, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                                bmp
                            }
                        }
                    }
                }.also { file.delete() }
            }.getOrDefault(emptyList())
        }
    }
    val p = pages
    if (p == null) Loading() else LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        items(p) { Image(it.asImageBitmap(), null, Modifier.fillMaxWidth(), contentScale = ContentScale.FillWidth) }
    }
}

// MARK: saved versions

private val VersionInfo.time: Long? get() = createdAt?.let(::parseTime)

private fun dayOf(ms: Long?): String = when {
    ms == null -> ""
    DateUtils.isToday(ms) -> "Today"
    DateUtils.isToday(ms + DateUtils.DAY_IN_MILLIS) -> "Yesterday"
    else -> java.text.SimpleDateFormat("MMM d", java.util.Locale.getDefault()).format(java.util.Date(ms))
}

private fun clockOf(ms: Long?): String = ms?.let { java.text.DateFormat.getTimeInstance(java.text.DateFormat.SHORT).format(java.util.Date(it)) } ?: ""

/** Agents wear their mark; people their initial. */
private fun VersionInfo.agent(): Agent? {
    val w = who.lowercase()
    return when {
        "claude" in w -> Agent.CLAUDE
        "codex" in w -> Agent.CODEX
        "puppy" in w || "agent" in w -> Agent.PUPPY
        else -> null
    }
}

@Composable
private fun WhoMark(v: VersionInfo, size: Dp) {
    val a = v.agent()
    if (a != null) AgentMark(a, size, MarkRole.Navigation) else Avatar(v.who, size)
}

/** The History tab: every saved version, newest first, by day. */
@Composable
fun CoreHistoryTab(store: Store, c: Computer) {
    var list by remember(c.id) { mutableStateOf<VersionList?>(null) }
    var error by remember(c.id) { mutableStateOf<String?>(null) }
    var more by remember(c.id) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    suspend fun load(next: Boolean) {
        val core = store.core ?: return
        more = next
        try { list = core.versions(c.id, next); error = null } catch (e: Exception) { if (!next) error = e.text() }
        more = false
    }
    LaunchedEffect(c.id) { load(false) }
    Column {
        val l = list
        when {
            l != null -> {
                if (l.versions.isEmpty()) Empty(R.drawable.ms_history, "No versions yet", "Every time an Agent finishes, a version is saved here.")
                l.versions.groupBy { dayOf(it.time) }.forEach { (day, vs) ->
                    GroupHeader(day)
                    vs.forEach { v ->
                        ListItem(
                            leadingContent = { WhoMark(v, 28.dp) },
                            headlineContent = { Text(v.message.ifEmpty { "Saved" }, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                            supportingContent = { Text(listOf(clockOf(v.time), v.who).filter { it.isNotEmpty() }.joinToString(" · "), maxLines = 1) },
                            trailingContent = if (v.current) ({ Text("Now", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant) }) else null,
                            modifier = Modifier.clickable { store.push(Route.CommitR(c.id, v.id)) },
                        )
                    }
                }
                if (l.hasMore) TextButton({ scope.launch { load(true) } }, Modifier.padding(horizontal = 8.dp), enabled = !more) {
                    Text(if (more) "Loading…" else "Show older versions")
                }
            }
            error != null -> Empty(R.drawable.ms_error, "Couldn’t read versions", error!!) {
                Button({ scope.launch { load(false) } }) { Text("Try again") }
            }
            else -> Loading()
        }
    }
}

/** One saved version: who saved it and which files it changed. */
@Composable
fun CoreVersionScreen(store: Store, cid: String, id: String) {
    var v by remember(cid, id) { mutableStateOf<VersionInfo?>(null) }
    var error by remember(cid, id) { mutableStateOf<String?>(null) }
    LaunchedEffect(cid, id) {
        try { v = store.core?.version(cid, id) } catch (e: Exception) { error = e.text() }
    }
    val k = v
    Scaffold(topBar = { BackBar(store, { TwoLine(k?.message?.ifEmpty { "Saved" } ?: "", k?.let { "${dayOf(it.time)} ${clockOf(it.time)}" } ?: "") }) }) { pad ->
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = pad.calculateTopPadding(), bottom = 32.dp)) {
            when {
                k != null -> {
                    item {
                        Row(Modifier.padding(16.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            WhoMark(k, 24.dp)
                            Text("${k.who} · ${dayOf(k.time)} ${clockOf(k.time)}", color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    item { GroupHeader("${k.changes.size} changed") }
                    items(k.changes, key = { it.path }) { f ->
                        ChangedItem(f) { if (f.kind != ChangeKind.DELETED) store.push(Route.FileR(cid, parts(f.path))) }
                    }
                }
                error != null -> item { Empty(R.drawable.ms_error, "Couldn’t read this version", error!!) }
                else -> item { Loading() }
            }
        }
    }
}

@Composable
private fun ChangedItem(f: ChangedFile, onClick: () -> Unit) {
    val (mark, tint) = when (f.kind) { ChangeKind.ADDED -> "A" to Green; ChangeKind.DELETED -> "D" to Red; ChangeKind.MODIFIED -> "M" to Orange }
    ListItem(
        leadingContent = {
            Box(Modifier.size(24.dp).background(tint.copy(alpha = 0.14f), RoundedCornerShape(6.dp)), contentAlignment = Alignment.Center) {
                Text(mark, color = tint, fontWeight = FontWeight.Bold, fontSize = 12.sp, fontFamily = FontFamily.Monospace)
            }
        },
        headlineContent = { Text(f.path.substringAfterLast('/'), maxLines = 1, overflow = TextOverflow.Ellipsis) },
        supportingContent = if (f.path.contains('/')) ({ Text(f.path.substringBeforeLast('/'), maxLines = 1, overflow = TextOverflow.Ellipsis) }) else null,
        modifier = Modifier.clickable(enabled = f.kind != ChangeKind.DELETED, onClick = onClick),
    )
}
