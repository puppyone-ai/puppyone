package ai.puppyone.mobile.ui

import ai.puppyone.mobile.R
import ai.puppyone.mobile.model.Agent
import ai.puppyone.mobile.model.Block
import ai.puppyone.mobile.model.Computer
import ai.puppyone.mobile.model.FileNode
import ai.puppyone.mobile.model.ShapeInfo
import ai.puppyone.mobile.model.Span
import ai.puppyone.mobile.model.Status
import ai.puppyone.mobile.model.hexColor
import androidx.compose.ui.draw.scale
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import uniffi.po_mobile.parseMarkdown

fun col(hex: String) = Color(hexColor(hex))

// MARK: marks

private val MARKS = mapOf(
    "macbook" to (R.drawable.mark_macbook_body to R.drawable.mark_macbook_white),
    "apple2" to (R.drawable.mark_apple2_body to R.drawable.mark_apple2_white),
    "lisa" to (R.drawable.mark_lisa_body to R.drawable.mark_lisa_white),
    "mac1984" to (R.drawable.mark_mac1984_body to R.drawable.mark_mac1984_white),
    "nextcube" to (R.drawable.mark_nextcube_body to R.drawable.mark_nextcube_white),
    "imacg3" to (R.drawable.mark_imacg3_body to R.drawable.mark_imacg3_white),
    "imacg4" to (R.drawable.mark_imacg4_body to R.drawable.mark_imacg4_white),
    "macpro13" to (R.drawable.mark_macpro13_body to R.drawable.mark_macpro13_white),
    "thinkpad" to (R.drawable.mark_thinkpad_body to R.drawable.mark_thinkpad_white),
    "spectrum" to (R.drawable.mark_spectrum_body to R.drawable.mark_spectrum_white),
    "cray1" to (R.drawable.mark_cray1_body to R.drawable.mark_cray1_white),
    "alto" to (R.drawable.mark_alto_body to R.drawable.mark_alto_white),
)

/** A computer's mark: the shape in its colour, its screen in white, and a blinking light while an Agent works. */
@Composable
fun ComputerMark(c: Computer, size: Dp, busy: Boolean = false, shapes: Map<String, ShapeInfo> = emptyMap()) =
    Mark(c.shape, c.color, size, busy, c.status == Status.OFFLINE, shapes[c.shape])

@Composable
fun Mark(shape: String, color: String, size: Dp, busy: Boolean = false, off: Boolean = false, info: ShapeInfo? = null) {
    val (body, white) = MARKS[shape] ?: MARKS.getValue("macbook")
    Box(Modifier.size(size).alpha(if (off) 0.45f else 1f)) {
        Icon(painterResource(body), null, Modifier.size(size), tint = col(color))
        Icon(painterResource(white), null, Modifier.size(size), tint = Color.White.copy(alpha = 0.95f))
        if (busy && info != null) BusyLight(info, color, size)
    }
}

@Composable
private fun BusyLight(info: ShapeInfo, color: String, size: Dp) {
    var on by remember { mutableStateOf(true) }
    LaunchedEffect(Unit) { while (true) { delay(550); on = !on } }
    if (!on) return
    val k = size.value / 24f
    val s = info.screen
    val l = info.led
    if (s != null) {
        Box(Modifier.offset(((s[0] + 1.5) * k).dp, ((s[1] + s[3] - 3.4) * k).dp).size((2.4 * k).dp, (1.6 * k).dp)
            .background(col(color), RoundedCornerShape((0.4 * k).dp)))
    } else if (l != null) {
        Box(Modifier.offset(((l[0] - 1.15) * k).dp, ((l[1] - 1.15) * k).dp).size((2.3 * k).dp).background(Color(0xFF8EF0A8), CircleShape))
    }
}

enum class MarkRole { Launcher, Navigation, Brand }

@Composable
fun AgentMark(agent: Agent, size: Dp, role: MarkRole = MarkRole.Launcher) {
    val mark = agent.artwork
    if (mark == null) {
        Sym(R.drawable.ms_terminal, size)
        return
    }
    val resource = when (role) {
        MarkRole.Navigation -> mark.navigation
        MarkRole.Launcher -> mark.launcher
        MarkRole.Brand -> mark.brand
    }
    val scale = when (role) {
        MarkRole.Navigation -> mark.navigationScale
        MarkRole.Launcher -> if (size < 16.dp) mark.compactScale else mark.scale
        MarkRole.Brand -> 1f
    }
    val tint = role == MarkRole.Navigation || (role == MarkRole.Launcher && mark.template)
    Image(
        painterResource(resource), agent.label, Modifier.size(size).scale(scale),
        colorFilter = if (tint) ColorFilter.tint(MaterialTheme.colorScheme.onSurface) else null,
    )
}

@Composable
fun Avatar(name: String, size: Dp) {
    Box(Modifier.size(size).clip(CircleShape).background(Color(0xFF8E5A5A)), contentAlignment = Alignment.Center) {
        Text(name.take(1).uppercase(), color = Color.White, fontSize = (size.value * 0.42f).sp, fontWeight = FontWeight.Medium)
    }
}

@Composable
fun Spinner(size: Dp = 20.dp) = CircularProgressIndicator(Modifier.size(size), strokeWidth = 2.5.dp)

@Composable
fun StatusDot(status: Status) {
    val c = when {
        status.isUp -> Green
        status == Status.OFFLINE -> MaterialTheme.colorScheme.outlineVariant
        else -> Orange
    }
    Box(Modifier.size(7.dp).background(c, CircleShape))
}

/** Seconds since a moment, ticking once a second. */
@Composable
fun rememberElapsed(since: Long?): Double {
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(since) { while (since != null) { delay(1000); now = System.currentTimeMillis() } }
    return since?.let { (now - it) / 1000.0 } ?: 0.0
}

// MARK: chat pieces

val RIBBON = mapOf("think" to Color(0xFFB9B7B2), "explore" to Color(0xFF2A78D6), "run" to Color(0xFFEB6834), "edit" to Color(0xFF1BAF7A))

fun runs(spans: List<Span>): List<Span> = buildList {
    for (s in spans) if (isNotEmpty() && last().kind == s.kind) set(lastIndex, last().copy(end = s.end)) else add(s)
}

/** Where an Agent's time went: one coloured run per kind of work. */
@Composable
fun Ribbon(spans: List<Span>, live: Boolean, modifier: Modifier = Modifier) {
    val rs = runs(spans)
    val total = maxOf(spans.lastOrNull()?.end ?: 1.0, 1.0)
    val weights = rs.map { maxOf(it.end - it.start, total / 80) } + if (live) listOf(total * 0.3) else emptyList()
    Row(modifier.width(84.dp).fillMaxHeight(), horizontalArrangement = Arrangement.spacedBy(2.dp)) {
        weights.forEachIndexed { i, w ->
            val color = if (i < rs.size) RIBBON[rs[i].kind] ?: Color.Gray else MaterialTheme.colorScheme.outlineVariant
            Box(Modifier.weight(w.toFloat()).fillMaxHeight().background(color, RoundedCornerShape(1.dp)))
        }
    }
}

/** Renders sample-data `Block`s by passing them through core's Markdown parser (`parseMarkdown`). */
@Composable
fun Blocks(blocks: List<Block>, modifier: Modifier = Modifier) {
    val parsed = remember(blocks) {
        val md = blocks.joinToString("\n\n") { b ->
            when (b.t) {
                "code" -> "```\n${b.text}\n```"
                "h" -> "### ${b.text}"
                "note" -> "> ${b.text}"
                "li" -> "- ${b.text}"
                else -> b.text
            }
        }
        parseMarkdown(md)
    }
    MarkdownBlocksView(parsed, modifier)
}

// MARK: files

fun fileIcon(n: FileNode): Int = when {
    n.isFolder -> R.drawable.ms_folder_filled
    n.ext == "md" || n.ext == "txt" -> R.drawable.ms_description
    n.ext in setOf("html", "js", "py", "rs", "css", "toml", "json") -> R.drawable.ms_code
    n.ext == "csv" -> R.drawable.ms_table
    n.ext in setOf("png", "jpg", "jpeg") -> R.drawable.ms_image
    else -> R.drawable.ms_description
}

@Composable
fun FileIcon(n: FileNode, size: Dp = 24.dp) =
    Icon(painterResource(fileIcon(n)), null, Modifier.size(size), tint = MaterialTheme.colorScheme.onSurfaceVariant)

@Composable
fun Sym(id: Int, size: Dp = 24.dp, tint: Color = MaterialTheme.colorScheme.onSurfaceVariant, modifier: Modifier = Modifier) =
    Icon(painterResource(id), null, modifier.size(size), tint = tint)

@Composable
fun Counts(add: Int, del: Int) {
    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        if (add > 0) Text("+$add", color = Green, style = MaterialTheme.typography.labelMedium)
        if (del > 0) Text("−$del", color = Red, style = MaterialTheme.typography.labelMedium)
    }
}

@Composable
fun Author(a: String, size: Dp, userName: String) {
    val agent = Agent.entries.firstOrNull { it.key == a }
    if (agent != null) AgentMark(agent, size, MarkRole.Navigation) else Avatar(userName, size)
}

@Composable
fun Centered(modifier: Modifier = Modifier, content: @Composable () -> Unit) =
    BoxWithConstraints(modifier.fillMaxWidth().padding(vertical = 48.dp, horizontal = 32.dp), contentAlignment = Alignment.Center) { content() }
