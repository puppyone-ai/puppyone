package ai.puppyone.mobile.model

import androidx.compose.runtime.mutableStateMapOf
import kotlinx.coroutines.CoroutineScope
import uniffi.po_mobile.ComputerKind
import uniffi.po_mobile.FileEntry
import uniffi.po_mobile.FilesState
import uniffi.po_mobile.MachineTarget
import uniffi.po_mobile.Mobile

/** Snapshot captured at selection. A root listing also depends on its grants. */
internal data class FileLocation(
    val target: MachineTarget,
    val reads: Map<String, String>,
    val labels: Map<String, String>,
    val entry: String?,
) {
    val personal get() = target.kind == ComputerKind.DEVICE
}

/** A version lookup uses the control plane and never wakes the computer. */
internal class WorkspaceFiles(
    private val core: () -> Mobile?,
    private val personal: PersonalDirectory,
    private val find: (String) -> Computer?,
) {
    private val states = mutableStateMapOf<MachineTarget, FilesState>()

    fun location(c: Computer?): FileLocation? {
        val target = c?.target ?: return null
        return FileLocation(target, c.readAdmissions, c.folderLabels, c.entryFolder)
    }

    private fun current(place: FileLocation) =
        core() != null && location(find(place.target.id)) == place

    fun state(place: FileLocation): FilesState =
        if (place.personal) FilesState.Ready else states[place.target] ?: FilesState.Closed

    fun open(place: FileLocation, again: Boolean = false) {
        if (place.personal || !current(place)) return
        val client = core() ?: return
        client.openFiles(place.target, again)
        states[place.target] = client.filesState(place.target)
    }

    fun changed(id: String) {
        val client = core() ?: return
        val target = find(id)?.target?.takeIf { it.kind == ComputerKind.CLOUD } ?: return
        states[target] = client.filesState(target)
    }

    fun remove(c: Computer) { c.target?.let(states::remove) }
    fun clear() = states.clear()

    private fun folder(place: FileLocation, id: String) =
        personal.grant(place.target.id, id, admission = requireNotNull(place.reads[id]))

    fun entries(scope: CoroutineScope, place: FileLocation, path: String) =
        PageRead(scope, { current(place) && state(place) == FilesState.Ready }) {
            when {
                !place.personal -> requireNotNull(core()).listFiles(place.target, path)
                path.isEmpty() -> place.labels.map { (id, label) ->
                    FileEntry(id, label, true, "folder", null, "", null, "", null)
                }
                else -> {
                    val id = path.substringBefore('/')
                    folder(place, id).listFiles(path.substringAfter('/', "")).map { it.copy(path = "$id/${it.path}") }
                }
            }
        }

    fun content(scope: CoroutineScope, place: FileLocation, path: List<String>) =
        PageRead(scope, { current(place) && state(place) == FilesState.Ready }) {
            if (place.personal) folder(place, path.first()).readFile(path.drop(1).joinToString("/"))
            else requireNotNull(core()).readFile(place.target, path.joinToString("/"))
        }

    fun versions(scope: CoroutineScope, place: FileLocation) =
        PageRead(scope, { current(place) && !place.personal }) { more ->
            requireNotNull(core()).versions(place.target, more)
        }

    fun version(scope: CoroutineScope, place: FileLocation, id: String) =
        PageRead(scope, { current(place) && !place.personal }) {
            requireNotNull(core()).version(place.target, id)
        }
}
