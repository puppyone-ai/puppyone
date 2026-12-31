package ai.puppyone.mobile.screen

import android.graphics.Bitmap
import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import java.nio.ByteBuffer
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicReference
import uniffi.po_mobile.DisplayChoice
import uniffi.po_mobile.LiveScreen
import uniffi.po_mobile.ScreenControl
import uniffi.po_mobile.ScreenEvents
import uniffi.po_mobile.ScreenState
import uniffi.po_mobile.VideoOutput

/**
 * One computer's live screen, shared by every view showing it (screen tab, camera pill, full screen).
 * The stream opens with the first view and ends a moment after the last one goes.
 */
class ScreenFeed internal constructor(
    private val open: (ScreenEvents, VideoOutput) -> LiveScreen?,
) {
    private var revoked = false
    private val release = Runnable { if (users == 0) close() }

    var state by mutableStateOf<ScreenState>(ScreenState.Opening(""))
        private set
    var image by mutableStateOf<ImageBitmap?>(null)
        private set
    /** The remote display, in its pixels. */
    var width by mutableIntStateOf(0)
        private set
    var height by mutableIntStateOf(0)
        private set
    @Volatile private var live: LiveScreen? = null
    private var users = 0
    @Volatile private var pictures: Pictures? = null
    var displays by mutableStateOf(emptyList<DisplayChoice>())
        private set

    internal val input = ScreenInput { enabled ->
        val stream = live
        if (stream == null || enabled && (revoked || users == 0)) ScreenControl.UNAVAILABLE
        else {
            stream.enableInput(enabled)
            stream.controlState()
        }
    }

    fun selectDisplay(id: String) {
        if (live?.selectDisplay(id) != true) return
        state = ScreenState.Opening("")
        width = 0
        height = 0
        image = null
        input.observe(ScreenControl.UNAVAILABLE)
    }
    private val main = Handler(Looper.getMainLooper())
    private companion object { val decode = Executors.newSingleThreadExecutor() }

    fun attach() {
        if (revoked) return
        main.removeCallbacks(release)
        users += 1
        if (live != null) {
            input.observe(live?.controlState() ?: ScreenControl.UNAVAILABLE)
            return
        }
        val next = Pictures()
        pictures = next
        live = runCatching { open(next, next.decoder) }.getOrNull()
        if (live == null) {
            next.close()
            pictures = null
        }
        state = live?.state() ?: ScreenState.Failed("The screen couldn’t open.")
        displays = live?.displayChoices().orEmpty()
        input.observe(live?.controlState() ?: ScreenControl.UNAVAILABLE)
        next.frame()
    }

    fun detach() {
        if (users == 0) return
        users -= 1
        if (users == 0) {
            input.release()
            main.postDelayed(release, 2000)
        }
    }

    internal fun revoke() {
        revoked = true
        main.removeCallbacks(release)
        close()
    }

    private fun close() {
        input.release()
        live?.leave()
        live = null
        image = null
        users = 0
        width = 0; height = 0
        pictures?.close()
        pictures = null
        input.observe(ScreenControl.UNAVAILABLE)
        displays = emptyList()
        state = ScreenState.Opening("")
    }

    /** One bounded presentation slot per attachment, shared by both transports. */
    private inner class Pictures : ScreenEvents, AutoCloseable {
        private val pending = AtomicReference<Pair<ULong, Bitmap>?>()
        val decoder = VideoDecoder(::present)

        override fun close() {
            decoder.close()
            pending.set(null)
        }

        override fun changed() {
            main.post {
                if (pictures !== this) return@post
                val screen = live ?: return@post
                state = screen.state()
                input.observe(screen.controlState())
                displays = screen.displayChoices()
                if (state !is ScreenState.Live && state !is ScreenState.Opening) {
                    image = null
                    width = 0
                    height = 0
                }
            }
        }

        override fun frame() {
            val screen = live ?: return
            if (pictures !== this) return
            decode.execute {
                if (pictures !== this) return@execute
                val frame = screen.takeFrame() ?: return@execute
                val w = frame.width.toInt()
                val h = frame.height.toInt()
                if (w <= 0 || h <= 0 || frame.pixels.size.toLong() != w.toLong() * h * 4) return@execute
                val bitmap = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
                bitmap.copyPixelsFromBuffer(ByteBuffer.wrap(frame.pixels))
                present(frame.generation, bitmap)
            }
        }

        private fun present(generation: ULong, bitmap: Bitmap) {
            val frame = generation to bitmap
            val previous = pending.getAndUpdate { queued ->
                if (queued != null && queued.first > generation) queued else frame
            }
            if (previous != null) return
            main.post {
                val (run, latest) = pending.getAndSet(null) ?: return@post
                if (pictures !== this || live?.acceptsFrame(run) != true) return@post
                image = latest.asImageBitmap()
                width = latest.width
                height = latest.height
            }
        }
    }

    fun retry(wake: Boolean) {
        input.release()
        live?.retry(wake)
        input.observe(live?.controlState() ?: ScreenControl.UNAVAILABLE)
    }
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
