package ai.puppyone.mobile.model

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch

/**
 * A single visible query on the main dispatcher. Paging is serialized and
 * retains the last good page. A disposed or revoked read cannot publish even
 * when the native operation finishes after cancellation.
 */
internal class PageRead<T : Any>(
    private val scope: CoroutineScope,
    private val current: () -> Boolean,
    private val fetch: suspend (more: Boolean) -> T,
) {
    var value by mutableStateOf<T?>(null)
        private set
    var problem by mutableStateOf<Exception?>(null)
        private set
    var loading by mutableStateOf(false)
        private set
    private var ticket = 0L
    private var task: Job? = null

    fun load(more: Boolean = false) {
        if (loading || !current() || (more && value == null)) return
        val turn = ++ticket
        problem = null
        loading = true
        task = scope.launch {
            try {
                if (!current()) return@launch
                val result = fetch(more)
                ensureActive()
                if (ticket == turn && current()) value = result
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                ensureActive()
                if (ticket == turn && current()) problem = e
            } finally {
                if (ticket == turn) loading = false
            }
        }
    }

    fun clear() {
        ticket++
        task?.cancel()
        task = null
        loading = false
        value = null
        problem = null
    }
}
