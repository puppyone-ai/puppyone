package ai.puppyone.mobile.model

import uniffi.po_mobile.MachineTarget
import uniffi.po_mobile.PersonalComputerInfo

/** UI projection only. The Rust handle rechecks the grant, device and account on use. */
class PersonalDirectory {
    private var devices = emptyList<PersonalComputerInfo>()

    fun apply(snapshot: List<PersonalComputerInfo>): List<Computer> {
        devices = snapshot
        return snapshot.map { d ->
            Computer(d.target.id, d.name, if (d.platform in listOf("win32", "windows")) "thinkpad" else "macbook",
                "#667780", "device", if (d.online) Status.ONLINE else Status.OFFLINE, null, null, d.platform,
                d.lastSeenAt?.let(::parseTime)?.let(::compactTime), d.folders.filter { it.agentAdmission != null }.map { it.id },
                folderLabels = d.folders.associate { it.id to it.label }, paused = d.paused,
                registration = d.registration, entryFolder = d.entryFolder, target = d.target,
                readAdmissions = d.folders.associate { it.id to it.readAdmission },
                agentAdmissions = d.folders.mapNotNull { f -> f.agentAdmission?.let { f.id to it } }.toMap())
        }
    }

    fun grant(target: MachineTarget, id: String?, admission: String, agent: Boolean = false) =
        devices.firstOrNull { it.target == target && it.online && (!agent || !it.paused) }?.folders?.firstOrNull {
            val key = if (agent) it.agentAdmission else it.readAdmission
            it.id == id && admission == key
        }?.handle ?: error("Shared folder unavailable")
}
