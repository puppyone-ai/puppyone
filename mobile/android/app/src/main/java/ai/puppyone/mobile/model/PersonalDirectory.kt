package ai.puppyone.mobile.model

import uniffi.po_mobile.FileEntry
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

    fun grant(cid: String, id: String?, agent: Boolean = false, admission: String? = null) =
        devices.firstOrNull { it.target.id == cid && it.online }?.folders?.firstOrNull {
            val key = if (agent) it.agentAdmission else it.readAdmission
            it.id == id && key != null && (admission == null || admission == key)
        }?.handle ?: error("Shared folder unavailable")
}

suspend fun Store.listEntries(cid: String, path: String): List<FileEntry> {
    if (!requireNotNull(computer(cid)).personal) return requireNotNull(core).listFiles(cid, path)
    if (path.isEmpty()) return requireNotNull(computer(cid)).folderLabels.map { (id, label) ->
        FileEntry(id, label, true, "folder", null, "", null, "", null)
    }
    val id = path.substringBefore('/')
    return personal.grant(cid, id).listFiles(path.substringAfter('/', "")).map { it.copy(path = "$id/${it.path}") }
}

suspend fun Store.readEntry(cid: String, path: List<String>) = if (requireNotNull(computer(cid)).personal) {
    personal.grant(cid, path.first()).readFile(path.drop(1).joinToString("/"))
} else requireNotNull(core).readFile(cid, path.joinToString("/"))
