package ai.puppyone.mobile.model

import androidx.compose.runtime.mutableStateMapOf
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.text.DateFormat
import java.util.Date

/** Bundled preview. This local filesystem, terminal and machine lifecycle
 * are instantiated only by Store.sample. */
internal class SampleWorkspace(
    private val scope: CoroutineScope,
    private val directory: WorkspaceDirectory,
    private val data: SampleData,
    sync: () -> Unit,
    finished: (Chat) -> Unit,
) {
    val initiallyFolded = listOf("p44", "issues")
    val messages = SampleChats(scope, directory, this, sync, finished)
    val commits = mutableStateMapOf<String, List<Commit>>().apply { putAll(data.commits) }
    val createProgress = mutableStateMapOf<String, Float>()
    val terminal = mutableStateMapOf<String, List<String>>()
    private val fs = mutableStateMapOf<String, List<FileNode>>().apply { putAll(data.fs) }
    private val diffs = data.diffs
    private val computers get() = directory.computers
    private fun computer(id: String) = directory.computer(id)
    private var counter = 0

    private fun cidx(id: String) = computers.indexOfFirst { it.id == id }.takeIf { it >= 0 }
    private fun nextId(p: String) = "$p${++counter}"
    private val nowLabel get() = DateFormat.getTimeInstance(DateFormat.SHORT).format(Date())

    fun node(cid: String, path: List<String>): FileNode? {
        var kids = fs[cid] ?: return null
        var found: FileNode? = null
        for (p in path) {
            found = kids.firstOrNull { it.n == p } ?: return null
            kids = found.kids ?: emptyList()
        }
        return found
    }
    fun rootFolders(cid: String) = fs[cid] ?: emptyList()

    private fun editComputer(id: String, update: (Computer) -> Computer) {
        cidx(id)?.let { computers[it] = update(computers[it]) }
    }

    fun remove(id: String) {
        computers.removeAll { it.id == id }
        fs.remove(id)
        commits.remove(id)
        createProgress.remove(id)
        terminal.remove(id)
    }

    fun wake(cid: String) {
        if (computer(cid)?.status != Status.ASLEEP) return
        editComputer(cid) { it.copy(status = Status.WAKING) }
        scope.launch { delay(6000); editComputer(cid) { it.copy(status = Status.RUNNING) } }
    }
    fun sleep(cid: String) { if (computer(cid)?.isCloud == true) editComputer(cid) { it.copy(status = Status.ASLEEP) } }
    fun restart(cid: String) {
        editComputer(cid) { it.copy(status = Status.RESTARTING) }
        directory.chats.filter { it.c == cid && it.st == ChatState.WORKING }.forEach { messages.stop(it.id) }
        scope.launch { delay(4000); editComputer(cid) { it.copy(status = Status.RUNNING) } }
    }
    fun renameComputer(cid: String, name: String) { if (name.isNotBlank()) editComputer(cid) { it.copy(name = name) } }
    fun setLook(cid: String, shape: String, color: String) = editComputer(cid) { it.copy(shape = shape, color = color) }
    fun setSleepAfter(cid: String, v: String) = editComputer(cid) { it.copy(sleepAfter = v) }

    internal fun createComputer(name: String, shape: String, color: String, size: String, region: String): String {
        val id = nextId("m")
        computers.add(Computer(id, name, shape, color, "cloud", Status.CREATING, size, region, null, null, listOf("workspace")))
        fs[id] = listOf(FileNode("workspace", "Now", null, emptyList()))
        createProgress[id] = 0f
        scope.launch {
            for (i in 1..10) {
                delay(650)
                if (computer(id) == null) return@launch
                createProgress[id] = i / 10f
            }
            editComputer(id) { it.copy(status = Status.RUNNING) }
            createProgress.remove(id)
        }
        return id
    }

    fun restore(cid: String, commitId: String) {
        val c = commits[cid]?.firstOrNull { it.id == commitId } ?: return
        val undo = Commit(nextId("r"), "Today", nowLabel, "you", "Restore “${c.msg}”", null, c.files.map { FileChange("M", it.path, it.del, it.add) })
        commits[cid] = listOf(undo) + (commits[cid] ?: emptyList())
    }

    fun diff(path: String, add: Int, del: Int) = diffs[path] ?: DiffLine.generic(path, add, del)

    // MARK: terminal

    fun runTerminal(cid: String, folder: String?, line: String) {
        val host = computer(cid)?.name?.lowercase()?.replace(" ", "-") ?: "pc"
        val out = mutableListOf("$host ${folder ?: "~"} $ $line")
        val kids = folder?.let { node(cid, it.split("/"))?.kids } ?: rootFolders(cid)
        val parts = line.trim().split(" ").filter { it.isNotEmpty() }
        when (parts.firstOrNull() ?: "") {
            "" -> {}
            "ls" -> out += kids.joinToString("  ") { if (it.isFolder) "${it.n}/" else it.n }
            "pwd" -> out += "/" + (folder ?: "home")
            "whoami" -> out += data.userName.lowercase()
            "date" -> out += Date().toString()
            "echo" -> out += parts.drop(1).joinToString(" ")
            "git" -> out += if (parts.getOrNull(1) == "log") (commits[cid] ?: emptyList()).take(5).map { "${it.id}  ${it.msg}" }
                            else listOf("On branch main", "nothing to commit, working tree clean")
            "clear" -> { terminal[cid] = emptyList(); return }
            "help" -> out += "ls  pwd  cd  echo  git status  git log  date  whoami  clear"
            else -> out += "${parts[0]}: command not found"
        }
        terminal[cid] = (terminal[cid] ?: emptyList()) + out
    }
}
