package ai.puppyone.mobile.model

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.po_mobile.LiveChat
import uniffi.po_mobile.Mobile
import uniffi.po_mobile.CreationIntent
import uniffi.po_mobile.prepareCloudCreation

/** Availability is a service contract, not the presence of sample data in assets. */
internal sealed interface Backend {
    val capabilities: Capabilities
    fun prepareCreation(previous: CreationIntent?, organizationId: String?, name: String, shape: String, color: String): CreationIntent
    data object Sample : Backend {
        override val capabilities = Capabilities(
            computerAdmin = true, terminal = true, chatEditing = true,
            attachments = true, provisioning = true, sizeAndRegion = true,
            previewScreen = true, localContent = true, ownComputerSetup = true,
            localAgents = Agent.entries, defaultAgent = Agent.CODEX,
        )
        override fun prepareCreation(previous: CreationIntent?, organizationId: String?, name: String, shape: String, color: String) =
            CreationIntent(null, name, shape, color, "sample")
    }
    class CoreBackend(val client: Mobile?) : Backend {
        override val capabilities = Capabilities(
            provisioning = client != null, requiresOrganization = true, deviceAccess = client != null,
            liveScreen = client != null, remoteContent = client != null, push = client != null,
        )

        override fun prepareCreation(previous: CreationIntent?, organizationId: String?, name: String, shape: String, color: String) =
            prepareCloudCreation(previous, requireNotNull(organizationId), name, shape, color)
        internal suspend fun accessDevices() = checkNotNull(client).accessDevices().map { device ->
            val row = AccessRow(device.displayName(), device.platform(), device.registration().takeLast(6), device.isCurrent())
            AccessInstallation(row) { device.revoke() }
        }

        suspend fun provision(intent: CreationIntent): String = checkNotNull(client).createCloudComputer(intent)
    }
}

data class Capabilities(
    val localContent: Boolean = false,
    val remoteContent: Boolean = false,
    val ownComputerSetup: Boolean = false,
    val localAgents: List<Agent> = emptyList(),
    val defaultAgent: Agent = Agent.PUPPY,
    val push: Boolean = false,
    val deviceAccess: Boolean = false,
    val previewScreen: Boolean = false,
    val liveScreen: Boolean = false,
    val computerAdmin: Boolean = false,
    val terminal: Boolean = false,
    val chatEditing: Boolean = false,
    val attachments: Boolean = false,
    val provisioning: Boolean = false,
    val requiresOrganization: Boolean = false,
    val sizeAndRegion: Boolean = false,
)

/** Exactly one reader per live handle. Calls from a busy stream collapse into
 * one follow-up; cancelling the job prevents a retired read touching the store. */
internal class ChatReader(
    scope: CoroutineScope,
    val live: LiveChat,
    apply: (ChatSnapshot) -> Unit,
) {
    private val changes = Channel<Unit>(Channel.CONFLATED)
    private val worker = scope.launch {
        val projection = ChatProjection()
        for (ignored in changes) {
            val snapshot = withContext(Dispatchers.Default) {
                projection.apply(live.readUpdate(projection.revision))
            }
            apply(snapshot)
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
