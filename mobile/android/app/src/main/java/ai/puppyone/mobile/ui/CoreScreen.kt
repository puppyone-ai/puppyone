package ai.puppyone.mobile.ui

// A computer's live screen through the shared core: desktop's RFB stream, drawn natively.

import ai.puppyone.mobile.R
import ai.puppyone.mobile.model.Store
import android.graphics.Bitmap
import android.os.Handler
import android.os.Looper
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.nio.ByteBuffer
import java.util.concurrent.Executors
import uniffi.po_mobile.DisplayChoice
import uniffi.po_mobile.LiveScreen
import uniffi.po_mobile.Mobile
import uniffi.po_mobile.ScreenEvents
import uniffi.po_mobile.ScreenState

/**
 * One computer's live screen, shared by every view showing it (screen tab, camera pill, full screen).
 * The stream opens with the first view and ends a moment after the last one goes.
 */
class ScreenFeed(val cid: String) {
    var state by mutableStateOf<ScreenState>(ScreenState.Opening(""))
    var image by mutableStateOf<ImageBitmap?>(null)
    /** The remote display, in its pixels. */
    var width by mutableIntStateOf(0)
    var height by mutableIntStateOf(0)
    @Volatile private var live: LiveScreen? = null
    private var users = 0
    private var video: VideoDecoder? = null
    var canControl by mutableStateOf(false)
    var displays by mutableStateOf(emptyList<DisplayChoice>())
    fun enableInput(enabled: Boolean) = live?.enableInput(enabled) == true
    fun selectDisplay(id: String) {
        if (live?.selectDisplay(id) != true) return
        state = ScreenState.Opening("")
        width = 0
        height = 0
        image = null
        canControl = false
    }
    private val main = Handler(Looper.getMainLooper())
    private companion object { val decode = Executors.newSingleThreadExecutor() }

    fun attach(core: Mobile) {
        users += 1
        if (live != null) return
        val events = object : ScreenEvents {
            override fun changed() { main.post { live?.let {
                state = it.state()
                canControl = it.canControl()
                displays = it.displayChoices()
            } } }
            override fun frame() { pull() }
        }
        live = runCatching {
            if (cid.startsWith("device:")) {
                lateinit var output: VideoDecoder
                // One pending decoded picture. Do not retain a backlog on the
                // main thread or show a picture from a superseded display.
                val pending = java.util.concurrent.atomic.AtomicReference<Pair<ULong, android.graphics.Bitmap>?>()
                output = VideoDecoder { generation, frame ->
                    if (pending.getAndSet(generation to frame) == null) main.post {
                        val (run, bitmap) = pending.getAndSet(null) ?: return@post
                        if (video === output && live?.acceptsFrame(run) == true) {
                            image = bitmap.asImageBitmap()
                            width = bitmap.width
                            height = bitmap.height
                        }
                    }
                }
                video = output
                core.openPersonalScreen(cid, events, output)
            } else core.openScreen(cid, true, events)
        }.getOrNull()
        state = live?.state() ?: ScreenState.Failed("The screen couldn’t open.")
        displays = live?.displayChoices().orEmpty()
        canControl = live?.canControl() == true
        pull()
    }

    fun detach() {
        users -= 1
        main.postDelayed({ if (users <= 0) close() }, 2000)
    }

    fun close() {
        live?.leave(); live = null; image = null; users = 0
        width = 0; height = 0
        video?.close(); video = null; canControl = false; displays = emptyList()
        state = ScreenState.Opening("")
    }

    private fun pull() {
        decode.execute {
            val l = live ?: return@execute
            val f = l.takeFrame() ?: return@execute
            val w = f.width.toInt(); val h = f.height.toInt()
            if (w <= 0 || h <= 0 || f.pixels.size < w * h * 4) return@execute
            // RGBA, as `ARGB_8888` lays its bytes out.
            val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888).apply { copyPixelsFromBuffer(ByteBuffer.wrap(f.pixels)) }
            val img = bmp.asImageBitmap()
            main.post {
                if (live !== l) return@post
                image = img
                if (width != w) width = w
                if (height != h) height = h
            }
        }
    }

    fun retry(wake: Boolean) { live?.retry(wake) }
    /** `p` in the remote display's pixels. */
    fun move(p: Offset) { live?.pointer(px(p.x), px(p.y), 0u) }
    fun click(p: Offset) {
        val x = px(p.x); val y = px(p.y)
        live?.pointer(x, y, 0u); live?.pointer(x, y, 1u); live?.pointer(x, y, 0u)
    }
    fun type(text: String) { live?.typeText(text) }
    fun press(key: String) { live?.press(key) }

    private fun px(v: Float): UShort = v.coerceIn(0f, 65535f).toInt().toUShort()
}

/** The live picture; once you've taken over, drag moves the pointer and a tap clicks. */
@Composable
fun LiveScreenView(store: Store, cid: String, modifier: Modifier = Modifier, interactive: Boolean = false, compact: Boolean = false) {
    val feed = store.screen(cid)
    // The compact pill is a passive observer, never a request to wake compute.
    if (!compact) DisposableEffect(feed) {
        store.core?.let { feed.attach(it) }
        onDispose { feed.detach() }
    }
    val live = feed.state is ScreenState.Live
    LaunchedEffect(feed.canControl, live) {
        if (!feed.canControl || !live) store.tookOver.remove(cid)
    }
    val ratio = if (feed.width > 0 && feed.height > 0) feed.width.toFloat() / feed.height else 4f / 3f
    var view by remember { mutableStateOf(IntSize.Zero) }
    fun remote(p: Offset) = if (view.width == 0 || view.height == 0) Offset.Zero else
        Offset(p.x.coerceIn(0f, view.width.toFloat()) / view.width * feed.width, p.y.coerceIn(0f, view.height.toFloat()) / view.height * feed.height)
    Box(
        modifier.aspectRatio(ratio).background(Color.Black)
            .then(if (interactive && live && feed.canControl) Modifier
                .pointerInput(cid) { view = size; detectTapGestures { feed.click(remote(it)) } }
                .pointerInput(cid) { view = size; detectDragGestures { ch, _ -> feed.move(remote(ch.position)) } }
            else Modifier),
        contentAlignment = Alignment.Center,
    ) {
        feed.image?.let { Image(it, null, Modifier.fillMaxSize().alpha(if (live) 1f else 0.35f), contentScale = ContentScale.FillBounds) }
        if (!compact && !live) StateLine(feed)
    }
}

/** Why there's no live picture yet, and the way on. */
@Composable
private fun StateLine(feed: ScreenFeed) {
    Column(Modifier.padding(16.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        val text: String
        var action: Pair<String, () -> Unit>? = null
        when (val s = feed.state) {
            is ScreenState.Opening -> { CircularProgressIndicator(Modifier.size(28.dp), color = Color.White); text = s.stage.ifEmpty { "Connecting…" } }
            ScreenState.Asleep -> { text = "Asleep"; action = "Wake" to { feed.retry(true) } }
            ScreenState.PlanRequired -> text = "Your plan doesn’t include a screen."
            is ScreenState.NoDesktop -> text = if (s.pending) "Adding a desktop to this computer…" else "This computer has no desktop."
            ScreenState.Off -> text = "Its screen is turned off."
            ScreenState.Unavailable -> text = "No screen here."
            is ScreenState.Failed -> { text = s.message; action = "Try again" to { feed.retry(false) } }
            is ScreenState.Live -> text = ""
        }
        Text(text, color = Color.White.copy(alpha = 0.85f), fontSize = 13.sp, textAlign = TextAlign.Center)
        action?.let { (label, run) ->
            FilledTonalButton(run, colors = ButtonDefaults.filledTonalButtonColors(containerColor = Color.White.copy(alpha = 0.15f), contentColor = Color.White)) { Text(label) }
        }
    }
}

/** Typing on the computer while you're in control. */
@Composable
fun ScreenKeyboard(feed: ScreenFeed, name: String, modifier: Modifier = Modifier) {
    var text by remember { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    Row(modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        listOf("escape" to "Esc", "tab" to "Tab", "backspace" to "⌫").forEach { (key, label) ->
            FilledTonalButton({ feed.press(key) }, Modifier.height(40.dp),
                colors = ButtonDefaults.filledTonalButtonColors(containerColor = Color.White.copy(alpha = 0.15f), contentColor = Color.White)) { Text(label) }
        }
        TextField(
            text, { text = it }, Modifier.weight(1f).focusRequester(focus),
            placeholder = { Text("Type on $name") }, singleLine = true, shape = RoundedCornerShape(20.dp),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send, autoCorrectEnabled = false),
            keyboardActions = KeyboardActions(onSend = { feed.type(text); feed.press("enter"); text = "" }),
            colors = TextFieldDefaults.colors(
                focusedContainerColor = Color.White.copy(alpha = 0.14f), unfocusedContainerColor = Color.White.copy(alpha = 0.14f),
                focusedTextColor = Color.White, unfocusedTextColor = Color.White,
                focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent,
            ),
        )
    }
}
