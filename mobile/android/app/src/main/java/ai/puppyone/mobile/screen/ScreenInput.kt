package ai.puppyone.mobile.screen

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import uniffi.po_mobile.ScreenControl

/** One shared control for the computer, expanded chat panel and full-screen
 * views. Only the stream can acknowledge a takeover or withdraw its lease. */
internal class ScreenInput(
    initial: ScreenControl = ScreenControl.UNAVAILABLE,
    private val change: (Boolean) -> ScreenControl,
) {
    private var state by mutableStateOf(initial)
    val enabled get() = state == ScreenControl.ENABLED
    val available get() = state != ScreenControl.UNAVAILABLE

    fun toggle() {
        if (available) state = change(!enabled)
    }

    fun release() {
        if (enabled) state = change(false)
    }

    internal fun observe(next: ScreenControl) { state = next }
}
