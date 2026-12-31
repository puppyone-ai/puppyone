package ai.puppyone.mobile.model

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import uniffi.po_mobile.MobileException
import uniffi.po_mobile.PersonalHistoryChange
import uniffi.po_mobile.PersonalHistoryPage
import uniffi.po_mobile.PersonalHistoryUpdate
import uniffi.po_mobile.ServerHistoryFeed

internal val Computer.historyLocations: List<AgentLocation>
    get() = folders.distinct().sorted().mapNotNull(::agentLocation)

internal interface HistoryUpdates : AutoCloseable {
    suspend fun next(): PersonalHistoryUpdate?
}

internal class NativeHistoryUpdates(private val source: ServerHistoryFeed) : HistoryUpdates {
    override suspend fun next(): PersonalHistoryUpdate? = source.nextHistory()
    override fun close() = source.use { it.stopHistory() }
}

/** One foreground reader. Rust owns network scheduling, admission checks
 * and retry policy. Never let an older visit close a newer subscription. */
internal class ServerHistory {
    private var feed: HistoryUpdates? = null
    private var owner: String? = null
    var loading by mutableStateOf(true)
        private set
    var failure by mutableStateOf<String?>(null)
        private set

    fun stop(computer: String? = null) {
        if (computer != null && owner != computer) return
        val previous = feed
        owner = null
        feed = null
        loading = false
        failure = null
        previous?.close()
    }

    suspend fun follow(
        computer: String,
        locations: List<AgentLocation>,
        current: () -> Boolean,
        open: () -> HistoryUpdates,
        apply: (folder: String, page: PersonalHistoryPage?) -> Unit,
    ) {
        currentCoroutineContext().ensureActive()
        if (!current()) return
        stop()
        if (locations.isEmpty()) return
        owner = computer
        loading = true
        val grants = locations.associate { it.folder to it.admission }
        val source = try {
            open()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            fail(error)
            return
        }
        feed = source
        try {
            while (true) {
                val update = source.next() ?: break
                currentCoroutineContext().ensureActive()
                if (feed !== source || !current() || grants[update.folder] != update.admission) return
                loading = update.loading
                failure = update.issue
                when (val change = update.change) {
                    is PersonalHistoryChange.Available -> apply(update.folder, change.page)
                    PersonalHistoryChange.Denied -> apply(update.folder, null)
                    PersonalHistoryChange.Unavailable -> Unit
                }
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            currentCoroutineContext().ensureActive()
            if (feed === source && current()) fail(error)
        } finally {
            if (feed === source) {
                feed = null
                loading = false
                source.close()
            }
        }
    }

    private fun fail(error: Exception) {
        loading = false
        failure = (error as? MobileException.Failed)?.reason ?: "Couldn’t load chat groups."
    }
}
