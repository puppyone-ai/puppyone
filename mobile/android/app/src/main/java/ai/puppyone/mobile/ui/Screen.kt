package ai.puppyone.mobile.ui

import ai.puppyone.mobile.R
import ai.puppyone.mobile.model.Store
import android.app.Activity
import android.content.pm.ActivityInfo
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentSize
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ColorMatrix
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.lerp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.foundation.Canvas
import androidx.compose.runtime.withFrameMillis
import kotlinx.coroutines.launch
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import kotlin.math.sin

// MARK: the screen around the camera

private val PillW = 176.dp
private val PillH = 32.dp

/** How tall the pulled-down panel is on a phone this wide (from the top of the window). */
fun panelHeight(screenW: Dp): Dp = 6.dp + 44.dp + (screenW - 16.dp - 24.dp) * (10f / 16f) + 12.dp + 40.dp + 10.dp + 4.dp + 8.dp

/**
 * A cloud computer's live screen, hung on the front camera while its chat is open.
 * Collapsed: a black pill around the camera (the computer, a live thumbnail). Pulled down: it grows into the screen.
 */
@Composable
fun CameraScreen(store: Store) {
    val ch = store.screenChat ?: return
    val c = store.computer(ch.c) ?: return
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current
    val screenW = LocalConfiguration.current.screenWidthDp.dp
    val panelW = screenW - 16.dp
    val panelH = panelHeight(screenW) - 6.dp
    // Centre on the real camera hole when the phone reports one.
    val view = LocalView.current
    val hole = remember(view) {
        view.rootWindowInsets?.displayCutout?.boundingRectTop?.takeIf { !it.isEmpty }?.let { r ->
            with(density) { Offset(r.exactCenterX().toDp().value, r.exactCenterY().toDp().value) }
        }
    }
    val holeX = hole?.x?.dp ?: (screenW / 2)
    val holeY = hole?.y?.dp ?: 24.dp
    val p = remember { Animatable(if (store.screenExpanded) 1f else 0f) }
    LaunchedEffect(store.screenExpanded) { p.animateTo(if (store.screenExpanded) 1f else 0f, spring(dampingRatio = 0.82f, stiffness = 380f)) }
    var full by remember { mutableStateOf(false) }
    // The status bar is the system's window and swallows touches; while the pill is up it takes the status bar's place
    // (like the iPhone island). A swipe from the top edge still shows the bars for a moment.
    val activity = LocalContext.current as? Activity
    DisposableEffect(activity) {
        val ctl = activity?.window?.let { WindowCompat.getInsetsController(it, it.decorView) }
        ctl?.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        ctl?.hide(WindowInsetsCompat.Type.statusBars())
        onDispose { ctl?.show(WindowInsetsCompat.Type.statusBars()) }
    }

    val k = p.value
    val w = lerp(PillW, panelW, k)
    val h = lerp(PillH, panelH, k)
    val top = lerp(holeY - PillH / 2, 6.dp, k)
    val left = lerp(holeX - PillW / 2, 8.dp, k)
    val r = lerp(16.dp, 34.dp, k)
    Box(
        Modifier.offset(left, top).size(w, h)
            .shadow((14 * k).dp, RoundedCornerShape(r))
            .clip(RoundedCornerShape(r)).background(Color.Black)
            .pointerInput(Unit) {
                detectVerticalDragGestures(
                    onDragEnd = {
                        val open = p.value > 0.4f
                        store.screenExpanded = open
                        scope.launch { p.animateTo(if (open) 1f else 0f, spring(dampingRatio = 0.82f, stiffness = 380f)) }
                    },
                ) { _, dy -> scope.launch { p.snapTo((p.value + dy / with(density) { 520.dp.toPx() }).coerceIn(0f, 1f)) } }
            }
            .pointerInput(Unit) { detectTapGestures { if (!store.screenExpanded) store.screenExpanded = true } },
    ) {
        if (k < 0.34f) Row(
            Modifier.wrapContentSize(Alignment.TopCenter, unbounded = true).requiredSize(PillW, PillH).alpha(1f - k * 3).padding(start = 10.dp, end = 5.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            ComputerMark(c, 18.dp, store.isBusy(c.id), store.shapes)
            Spacer(Modifier.weight(1f))
            if (store.capabilities.previewScreen) RemoteScreen(c.id, off = !c.status.isUp, modifier = Modifier.width(40.dp).clip(RoundedCornerShape(6.dp)))
            // Live only while its Agent works (the computer is awake then); a glance never wakes it.
            else if (ch.st == ai.puppyone.mobile.model.ChatState.WORKING) LiveScreenView(store, c.id, Modifier.width(40.dp).clip(RoundedCornerShape(6.dp)), compact = true)
            else Sym(R.drawable.ms_desktop_windows, 18.dp, tint = Color.White.copy(alpha = 0.7f))
        }
        if (k > 0.2f) Column(
            Modifier.wrapContentSize(Alignment.TopCenter, unbounded = true).requiredSize(panelW, panelH).alpha(((k - 0.2f) * 2).coerceIn(0f, 1f))
                .padding(start = 12.dp, end = 12.dp, bottom = 8.dp),
        ) {
            val input = store.screens.input(c.id)
            val mine = input.enabled
            Row(Modifier.fillMaxWidth().height(44.dp).padding(horizontal = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                ComputerMark(c, 16.dp, store.isBusy(c.id), store.shapes)
                Text(c.name, color = Color.White, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(start = 6.dp))
                Spacer(Modifier.weight(1f).width(40.dp))
                Box(Modifier.size(7.dp).background(if (mine) Orange else Color(0xFF34C759), CircleShape))
                Text(
                    if (mine) "Input enabled" else if (store.isBusy(c.id)) "${ch.agent.label} is using it" else c.status.label,
                    color = Color.White.copy(alpha = 0.6f), fontSize = 13.sp, modifier = Modifier.padding(start = 6.dp),
                )
            }
            ScreenWithControl(store, c.id, Modifier.clip(RoundedCornerShape(14.dp)))
            Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                FilledTonalButton(
                    input::toggle,
                    Modifier.weight(1f).height(40.dp), enabled = input.available,
                    colors = ButtonDefaults.filledTonalButtonColors(containerColor = Color.White.copy(alpha = 0.15f), contentColor = Color.White),
                ) {
                    Sym(if (mine) R.drawable.ms_undo else R.drawable.ms_pan_tool, 18.dp, tint = Color.White)
                    Text(if (mine) "Disable input" else "Enable input", modifier = Modifier.padding(start = 8.dp))
                }
                FilledTonalIconButton({ full = true }, Modifier.size(40.dp),
                    colors = IconButtonDefaults.filledTonalIconButtonColors(containerColor = Color.White.copy(alpha = 0.15f))) {
                    Sym(R.drawable.ms_open_in_full, 18.dp, tint = Color.White)
                }
            }
            Box(Modifier.fillMaxWidth().padding(top = 10.dp).clickable { store.screenExpanded = false }, contentAlignment = Alignment.Center) {
                Box(Modifier.size(32.dp, 4.dp).background(Color.White.copy(alpha = 0.35f), RoundedCornerShape(2.dp)))
            }
        }
    }
    if (full) FullScreen(store, c.id) { full = false }
}

/** The screen, plus the pointer you drive after taking over (drag moves it, tap clicks). */
@Composable
fun ScreenWithControl(store: Store, cid: String, modifier: Modifier = Modifier) {
    val c = store.computer(cid)
    val mine = store.screens.input(cid).enabled
    var pointer by remember { mutableStateOf<Offset?>(null) }
    if (store.capabilities.liveScreen) {
        Box(modifier) {
            LiveScreenView(store, cid, Modifier.fillMaxWidth(), interactive = mine)
            if (mine) Box(Modifier.matchParentSize().border(3.dp, Orange, RoundedCornerShape(14.dp)))
        }
        return
    }
    Box(modifier) {
        RemoteScreen(cid, off = !(c?.status?.isUp ?: false), pointer = if (mine) pointer else null,
            modifier = Modifier.fillMaxWidth().then(if (mine) Modifier.pointerInput(Unit) {
                detectDragGestures(onDragStart = { pointer = it }) { ch, _ -> pointer = ch.position }
            }.pointerInput(Unit) { detectTapGestures { pointer = it } } else Modifier))
        if (mine) Box(Modifier.matchParentSize().border(3.dp, Orange, RoundedCornerShape(14.dp)))
    }
}

// MARK: the remote computer's own screen

/** Drawn in proportions of its width, so one drawing serves the pill, the panel and full screen. */
@Composable
fun RemoteScreen(cid: String, off: Boolean = false, pointer: Offset? = null, modifier: Modifier = Modifier) {
    val t by produceState(0.0, off) {
        if (off) return@produceState
        while (true) withFrameMillis { value = it / 1000.0 }
    }
    val mute = if (off) ColorFilter.colorMatrix(ColorMatrix().apply { setToSaturation(0.25f) }) else null
    BoxWithConstraints(modifier.aspectRatio(16f / 10f).background(Brush.linearGradient(listOf(Color(0xFFDCE5F0), Color(0xFFEFE6DD))))) {
        val w = maxWidth
        val h = maxHeight
        Box(Modifier.fillMaxWidth().height(w * 0.034f).background(Color.White.copy(alpha = 0.6f)))
        val blink = ((t / 0.55).toInt() % 2 == 0) && !off
        when (cid) {
            "todo" -> {
                Win("localhost:5173 · 我的健身", 0.05f, 0.09f, 0.58f, 0.74f, w, h) {
                    Txt("我的健身", w * 0.032f, bold = true)
                    Txt("最近 8 周训练量（kg）", w * 0.024f, color = Color(0xFF8A8782))
                    Bars(listOf(40, 55, 48, 62, 58, 70, 66, 82), Color(0xFF2A78D6), if (off) null else t, w)
                }
                Win("Terminal", 0.53f, 0.42f, 0.42f, 0.5f, w, h) {
                    Txt("$ npm run build\n> vite build\n✓ 38 modules transformed\n${if (blink) "▍" else " "}", w * 0.021f, color = Color(0xFF55524D), mono = true)
                }
            }
            "bondi" -> Win("dashboard", 0.1f, 0.12f, 0.66f, 0.7f, w, h) {
                Txt("Orders", w * 0.032f, bold = true)
                Bars(listOf(30, 42, 38, 51, 47, 60, 55, 64), Color(0xFF5D7D9C), null, w)
            }
            "p44" -> Win("site — index.html", 0.08f, 0.1f, 0.76f, 0.76f, w, h) { Lines(listOf(70, 52, 84, 40, 66, 74, 30, 58), w) }
            "issues" -> Win("github.com · puppy-issues", 0.1f, 0.1f, 0.7f, 0.78f, w, h) {
                Txt("Issues", w * 0.032f, bold = true); Lines(listOf(80, 64, 72, 58, 76, 50), w)
            }
            else -> Win("Finder", 0.12f, 0.14f, 0.64f, 0.66f, w, h) { Lines(listOf(60, 45, 70), w) }
        }
        if (!off) {
            val pt = pointer?.let { with(LocalDensity.current) { Offset(it.x.toDp().value, it.y.toDp().value) } } ?: cursor(t, w.value, h.value)
            Canvas(Modifier.offset(pt.x.dp, pt.y.dp).size(maxOf(6.dp, w * 0.03f))) {
                val s = size.width
                val path = Path().apply {
                    moveTo(0f, 0f); lineTo(0f, s * 1.1f); lineTo(s * 0.3f, s * 0.82f); lineTo(s * 0.5f, s * 1.25f)
                    lineTo(s * 0.66f, s * 1.18f); lineTo(s * 0.46f, s * 0.76f); lineTo(s * 0.82f, s * 0.76f); close()
                }
                drawPath(path, Color.Black)
                drawPath(path, Color.White, style = Stroke(s * 0.08f))
            }
        }
        if (off) Box(Modifier.matchParentSize().background(Color.Black.copy(alpha = 0.18f)))
    }
}

private fun cursor(t: Double, w: Float, h: Float): Offset {
    val keys = listOf(floatArrayOf(0f, .56f, .46f), floatArrayOf(.3f, .31f, .62f), floatArrayOf(.55f, .70f, .30f), floatArrayOf(.8f, .48f, .70f), floatArrayOf(1f, .56f, .46f))
    val f = ((t % 7) / 7).toFloat()
    for (i in 0 until keys.size - 1) {
        val a = keys[i]; val b = keys[i + 1]
        if (f >= a[0] && f <= b[0]) {
            var k = (f - a[0]) / (b[0] - a[0]); k = k * k * (3 - 2 * k)
            return Offset((a[1] + (b[1] - a[1]) * k) * w, (a[2] + (b[2] - a[2]) * k) * h)
        }
    }
    return Offset(.56f * w, .46f * h)
}

@Composable
private fun Win(title: String, x: Float, y: Float, ww: Float, wh: Float, w: Dp, h: Dp, content: @Composable () -> Unit) {
    Column(
        Modifier.offset(w * x, h * y).size(w * ww, h * wh).shadow(w * 0.02f, RoundedCornerShape(w * 0.014f))
            .clip(RoundedCornerShape(w * 0.014f)).background(Color.White),
    ) {
        Row(Modifier.fillMaxWidth().height(w * 0.044f).background(Color(0xFFF1F0EE)).padding(horizontal = w * 0.016f),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(w * 0.009f)) {
            repeat(3) { Box(Modifier.size(w * 0.013f).background(Color(0xFFD5D2CD), CircleShape)) }
            Txt(title, w * 0.023f, color = Color(0xFF77746F))
        }
        Column(Modifier.padding(horizontal = w * 0.03f, vertical = w * 0.024f), verticalArrangement = Arrangement.spacedBy(w * 0.006f)) { content() }
    }
}

@Composable
private fun Txt(s: String, size: Dp, bold: Boolean = false, color: Color = Color(0xFF26251F), mono: Boolean = false) {
    val sp = with(LocalDensity.current) { size.toSp() }
    Text(s, fontSize = sp, lineHeight = sp * 1.3f, color = color, maxLines = 6, softWrap = false,
        fontWeight = if (bold) FontWeight.Bold else FontWeight.Normal, fontFamily = if (mono) FontFamily.Monospace else FontFamily.Default)
}

@Composable
private fun Bars(hs: List<Int>, color: Color, grow: Double?, w: Dp) {
    Row(Modifier.padding(top = w * 0.02f).height(w * 0.15f), verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(w * 0.011f)) {
        hs.forEachIndexed { i, v ->
            val k = if (i == hs.lastIndex && grow != null) 0.25f + 0.75f * ((sin(grow * 2 * Math.PI / 4.8) + 1) / 2).toFloat() else 1f
            Box(Modifier.weight(1f).height(w * 0.15f * (v / 100f) * k).background(color, RoundedCornerShape(topStart = w * 0.007f, topEnd = w * 0.007f)))
        }
    }
}

@Composable
private fun Lines(ws: List<Int>, w: Dp) {
    Column(Modifier.padding(top = w * 0.016f), verticalArrangement = Arrangement.spacedBy(w * 0.016f)) {
        ws.forEach { Box(Modifier.size(w * 0.5f * (it / 100f), w * 0.014f).background(Color(0xFFE6E4E0), RoundedCornerShape(50))) }
    }
}

// MARK: full screen

/** The whole phone, sideways, showing the computer's screen. */
@Composable
fun FullScreen(store: Store, cid: String, dismiss: () -> Unit) {
    val activity = LocalContext.current as? Activity
    DisposableEffect(Unit) {
        activity?.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        onDispose { activity?.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED }
    }
    Dialog(dismiss, DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        val input = store.screens.input(cid)
        val mine = input.enabled
        var typing by remember { mutableStateOf(false) }
        LaunchedEffect(mine) { if (!mine) typing = false }
        Box(Modifier.fillMaxSize().background(Color.Black), contentAlignment = Alignment.Center) {
            BoxWithConstraints(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                val feed = if (store.capabilities.liveScreen) store.screens.feed(cid) else null
                val aspect = if (feed != null && feed.width > 0 && feed.height > 0) feed.width.toFloat() / feed.height else 1.6f
                val wFit = minOf(maxWidth, maxHeight * aspect)
                ScreenWithControl(store, cid, Modifier.width(wFit))
            }
            if (mine && typing && store.capabilities.liveScreen) {
                ScreenKeyboard(store.screens.feed(cid), store.computer(cid)?.name ?: "", Modifier.align(Alignment.BottomCenter).padding(16.dp))
            }
            Row(Modifier.align(Alignment.TopStart).fillMaxWidth().padding(16.dp), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                FilledTonalIconButton(dismiss, colors = IconButtonDefaults.filledTonalIconButtonColors(containerColor = Color.White.copy(alpha = 0.15f))) {
                    Sym(R.drawable.ms_close_fullscreen, 20.dp, tint = Color.White)
                }
                Text(store.computer(cid)?.name ?: "", Modifier.weight(1f), color = Color.White, fontWeight = FontWeight.Medium, maxLines = 1)
                if (store.capabilities.liveScreen && store.computer(cid)?.personal == true) ScreenDisplayMenu(store, cid, full = true)
                if (mine && store.capabilities.liveScreen) FilledTonalIconButton({ typing = !typing }, colors = IconButtonDefaults.filledTonalIconButtonColors(containerColor = Color.White.copy(alpha = 0.15f))) {
                    Sym(R.drawable.ms_keyboard, 20.dp, tint = Color.White)
                }
                FilledTonalButton(input::toggle, enabled = input.available,
                    colors = ButtonDefaults.filledTonalButtonColors(containerColor = Color.White.copy(alpha = 0.15f), contentColor = Color.White)) {
                    Text(if (mine) "Disable input" else "Enable input")
                }
            }
        }
    }
}
