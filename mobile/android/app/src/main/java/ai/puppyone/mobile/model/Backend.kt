package ai.puppyone.mobile.model

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.po_mobile.ChatInfo
import uniffi.po_mobile.LiveChat
import uniffi.po_mobile.Mobile

/** Availability is a service contract, not the presence of sample data in assets. */
sealed interface Backend {
    val capabilities: Capabilities
    data object Sample : Backend {
        override val capabilities = Capabilities(computerAdmin = true, terminal = true, chatEditing = true,
            attachments = true, provisioning = true, sizeAndRegion = true)
    }
    class CoreBackend(val client: Mobile?) : Backend {
        override val capabilities = Capabilities(provisioning = client != null)

        suspend fun provision(name: String, shape: String, color: String, operation: String, organizationId: String): String =
            checkNotNull(client).createComputerInOrganization(organizationId, name, shape, color, operation)
    }
}

data class Capabilities(
    val computerAdmin: Boolean = false,
    val terminal: Boolean = false,
    val chatEditing: Boolean = false,
    val attachments: Boolean = false,
    val provisioning: Boolean = false,
    val sizeAndRegion: Boolean = false,
)

/** Exactly one reader per live handle. Calls from a busy stream collapse into
 * one follow-up; cancelling the job prevents a retired read touching the store. */
internal class ChatReader(
    scope: CoroutineScope,
    val live: LiveChat,
    apply: (ChatInfo, List<Turn>) -> Unit,
) {
    private val changes = Channel<Unit>(Channel.CONFLATED)
    private val worker = scope.launch {
        var revision = 0uL
        val turns = mutableMapOf<String, Turn>()
        for (ignored in changes) {
            val (info, rows) = withContext(Dispatchers.Default) {
                val patch = live.readUpdate(revision)
                revision = patch.revision
                if (patch.reset) turns.clear()
                for (row in patch.info.turns) turns[row.id] = Turn.of(row)
                if (turns.size != patch.order.size) turns.keys.retainAll(patch.order.toSet())
                patch.info to patch.order.mapNotNull { turns[it] }
            }
            apply(info, rows)
            delay(50)
        }
    }

    fun refresh() { changes.trySend(Unit) }
    fun leave() {
        changes.close()
        worker.cancel()
        live.leave()
    }
}
