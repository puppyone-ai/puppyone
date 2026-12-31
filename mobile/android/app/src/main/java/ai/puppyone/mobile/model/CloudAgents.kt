package ai.puppyone.mobile.model

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import uniffi.po_mobile.ComputerAgentsInfo
import uniffi.po_mobile.MachineTarget
import uniffi.po_mobile.MobileAgentsInterface

/** Cloud CLI discovery is attached to one login. Personal computers use
 * their shared folder's ServerPicker, never this controller. */
internal class CloudAgents(private val current: (String) -> Computer?) {
    private val rows = mutableStateMapOf<String, ComputerAgentsInfo>()
    private var service by mutableStateOf<MobileAgentsInterface?>(null)
    private var login: Any? = null
    val connected get() = service != null

    private fun cloud(id: String) = current(id)?.takeIf { it.isCloud && it.target?.id == id }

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

    fun info(id: String) = rows[id]?.takeIf { it.target == cloud(id)?.target }

    fun refresh(id: String) {
        val source = cloud(id) ?: return
        val target = source.target ?: return
        val row = service?.computerInfo(target, source.name)
        if (row?.target == target) rows[id] = row else rows.remove(id)
    }

    private fun perform(target: MachineTarget, action: (MobileAgentsInterface) -> Boolean): Boolean {
        if (cloud(target.id)?.target != target) return false
        val agents = service ?: return false
        if (!action(agents)) return false
        refresh(target.id)
        return info(target.id)?.target == target
    }

    fun probe(target: MachineTarget) = perform(target) { it.probeStatus(target) }

    fun select(target: MachineTarget, cliId: String?, model: String? = null, effort: String? = null) =
        perform(target) { it.selectAgent(target, cliId, model, effort) }

    fun retry(target: MachineTarget, cliId: String) = perform(target) { it.retry(target, cliId) }
}
