package ai.puppyone.mobile.model

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive

/** Identity belongs to this listing, independent of the displayed suffix. */
internal class AccessRow(val name: String, val platform: String, val suffix: String, val current: Boolean)
internal class AccessInstallation(val row: AccessRow, val remove: suspend () -> Unit)

/** Navigation can cancel reads. A confirmed mutation runs once, even if
 * the page is reopened before the response reaches the app. */
internal class DeviceAccess(
    scope: CoroutineScope,
    private val read: suspend () -> List<AccessInstallation>,
) {
    var visible by mutableStateOf(false)
        private set
    private var removing = false
    private var command: (suspend () -> Unit)? = null
    private val page = PageRead(scope, { visible || removing }) {
        val remove = command
        command = null
        if (remove != null) {
            try {
                remove()
                currentCoroutineContext().ensureActive()
            } finally {
                if (currentCoroutineContext().isActive) removing = false
            }
        }
        if (visible) read() else emptyList()
    }

    val busy get() = page.loading
    val problem get() = page.problem
    val rows get() = page.value.orEmpty().map { it.row }

    fun show() {
        visible = true
        start(null)
    }

    fun confirm(row: AccessRow) {
        val entry = page.value?.firstOrNull { it.row === row && !it.row.current } ?: return
        start(entry)
    }

    private fun start(entry: AccessInstallation?) {
        if (!visible || busy) return
        page.clear()
        command = entry?.remove
        removing = entry != null
        page.load()
    }

    fun hide() {
        visible = false
        if (!removing) page.clear()
    }

    fun reset() {
        visible = false
        removing = false
        command = null
        page.clear()
    }
}
