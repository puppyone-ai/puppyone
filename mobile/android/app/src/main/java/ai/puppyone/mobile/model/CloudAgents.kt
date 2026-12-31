package ai.puppyone.mobile.model

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import uniffi.po_mobile.ComputerAgentsInfo
import uniffi.po_mobile.MobileAgentsInterface

/** Cloud CLI discovery is attached to one login. Personal computers use
 * their shared folder's ServerPicker, never this controller. */
internal class CloudAgents(private val current: (String) -> Computer?) {
    private val rows = mutableStateMapOf<String, ComputerAgentsInfo>()
    private var service by mutableStateOf<MobileAgentsInterface?>(null)
    private var login: Any? = null
    val connected get() = service != null

    private fun cloud(id: String) = current(id)?.takeIf { it.isCloud }

    fun connect(open: (refresh: (String) -> Unit) -> MobileAgentsInterface) {
        clear()
        val token = Any()
        login = token
        service = open { id -> if (login === token) refresh(id) }
    }

    fun remove(id: String) { rows.remove(id) }

    fun clear() {
        login = null
        val previous = service
        service = null
        rows.clear()
        if (previous != null) {
            try { previous.leave() } finally { (previous as? AutoCloseable)?.close() }
        }
    }

    fun info(id: String) = cloud(id)?.let { rows[id] }

    fun refresh(id: String) {
        val source = cloud(id) ?: return
        val agents = service ?: return
        rows[id] = agents.computerInfo(id, source.name)
    }

    private fun perform(id: String, action: (MobileAgentsInterface) -> Unit) {
        if (cloud(id) == null) return
        val agents = service ?: return
        action(agents)
        refresh(id)
    }

    fun probe(id: String) = perform(id) { it.probeStatus(id) }
    fun select(id: String, cliId: String?, model: String? = null, effort: String? = null) =
        perform(id) { it.selectAgent(id, cliId, model, effort) }

    fun retry(id: String, cliId: String) = perform(id) { it.retry(id, cliId) }
}
