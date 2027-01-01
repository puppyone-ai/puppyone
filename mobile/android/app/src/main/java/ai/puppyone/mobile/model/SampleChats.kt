package ai.puppyone.mobile.model

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.text.DateFormat
import java.util.Date

/** Scripted conversations for previews. They cannot reach a network or a
 * real session and do not participate in Rust approval reconciliation. */
internal class SampleChats(
    private val scope: CoroutineScope,
    private val directory: WorkspaceDirectory,
    private val workspace: SampleWorkspace,
    private val sync: () -> Unit,
    private val finished: (Chat) -> Unit,
) : ChatCommands {
    private val nowLabel get() = DateFormat.getTimeInstance(DateFormat.SHORT).format(Date())
    private fun computer(id: String) = directory.computer(id)
    private fun chat(id: String) = directory.chat(id)
    private fun editChat(id: String, f: (Chat) -> Chat) = directory.edit(id) { current ->
        val next = f(current)
        next.copy(activityRowId = next.turns.lastOrNull()?.id)
    }
    private fun editTurn(id: String, f: (Turn) -> Turn) = editChat(id) { ch ->
        if (ch.turns.isEmpty()) ch else ch.copy(turns = ch.turns.dropLast(1) + f(ch.turns.last()))
    }

    override fun setAgent(id: String, agent: Agent, model: String?, effort: String?) {
        editChat(id) { it.copy(a = agent.key, model = model, effort = effort) }
    }

    override fun send(chatId: String, text: String, attachments: List<String>): Boolean {
        val ch = chat(chatId) ?: return false
        val c = computer(ch.c) ?: return false
        val title = if (ch.turns.isEmpty() || ch.t == "New chat") text.take(28) else ch.t
        if (c.status == Status.OFFLINE) {
            editChat(chatId) { it.copy(t = title, st = ChatState.QUEUED, turns = it.turns + Turn(text, queued = true, startedAt = null, attachments = attachments)) }
            return true
        }
        editChat(chatId) { it.copy(t = title, st = ChatState.WORKING, tm = "Now", turns = it.turns + Turn(text, attachments = attachments)) }
        val script = genericScript(chat(chatId)!!, text)
        if (c.status == Status.ASLEEP || c.status == Status.WAKING) {
            workspace.wake(c.id)
            run(chatId, script, wake = true)
        } else run(chatId, script)
        sync()
        return true
    }

    override fun stop(chatId: String) {
        val ch = chat(chatId) ?: return
        if (ch.st != ChatState.WORKING || ch.turns.isEmpty()) return
        editTurn(chatId) { t ->
            t.copy(steps = t.steps.map { if (it.live) it.copy(live = false, m = "stopped") else it }, a = t.a + Block("note", "Stopped."), worked = elapsed(t))
        }
        editChat(chatId) { it.copy(st = ChatState.DONE, tm = nowLabel) }
        running.remove(chatId)?.cancel()
        sync()
    }

    override fun decide(chatId: String, decision: Decision, requestId: String?) {
        val ch = chat(chatId) ?: return
        val ask = ch.turns.lastOrNull()?.ask
        if (ch.st != ChatState.APPROVAL || ask == null) return
        editTurn(chatId) { it.copy(ask = null) }
        if (decision == Decision.ALWAYS) editChat(chatId) { it.copy(alwaysAllow = true) }
        if (decision == Decision.DENY) {
            editTurn(chatId) { it.copy(a = it.a + Block("p", "好，没推。分支还在 `fix/windows-build`，想推的时候再叫我。")) }
            editChat(chatId) { it.copy(st = ChatState.DONE, tm = nowLabel) }
            sync()
            return
        }
        editChat(chatId) { it.copy(st = ChatState.WORKING) }
        run(chatId, listOf(
            Sim.StepS(Step(StepKind.RUN, "Ran", ask.cmd, out = "To github.com:puppyone/puppyone.git\n * [new branch]      fix/windows-build -> fix/windows-build"), 2.4),
            Sim.Think(1.2),
            Sim.Answer(listOf(Block("p", "推上去了：`fix/windows-build` 已经在 GitHub 上，别人现在能看到这个分支。"))),
        ))
        sync()
    }

    private sealed interface Sim {
        data class Think(val s: Double) : Sim
        data class StepS(val step: Step, val s: Double) : Sim
        data class Answer(val blocks: List<Block>) : Sim
        data class AskS(val ask: Ask) : Sim
    }
    private val running = mutableMapOf<String, Job>()

    override fun retire(ids: Set<String>) {
        for (id in ids) running.remove(id)?.cancel()
    }

    private fun schedule(id: String, play: suspend () -> Unit) {
        val job = scope.launch(start = CoroutineStart.LAZY) { play() }
        running.put(id, job)?.cancel()
        job.invokeOnCompletion { if (running[id] === job) running.remove(id) }
        job.start()
    }

    private fun elapsed(t: Turn) = t.startedAt?.let { (System.currentTimeMillis() - it) / 1000.0 } ?: (t.worked ?: 0.0)

    private fun run(chatId: String, script: List<Sim>, wake: Boolean = false) {
        schedule(chatId) {
            if (wake) delay(6000)
            for (ev in script) {
                val ch = chat(chatId) ?: return@schedule
                val t0 = elapsed(ch.turns.last())
                when (ev) {
                    is Sim.Think -> {
                        delay((ev.s * 1000).toLong())
                        editTurn(chatId) { it.copy(tl = it.tl + Span("think", t0, t0 + ev.s, "Thinking")) }
                    }
                    is Sim.StepS -> {
                        val st = ev.step.copy(live = true, v = if (ev.step.v == "Ran") "Running" else ev.step.v)
                        editTurn(chatId) { it.copy(steps = it.steps + st) }
                        sync()
                        delay((ev.s * 1000).toLong())
                        editTurn(chatId) { t ->
                            t.copy(
                                steps = t.steps.map {
                                    if (it.key != st.key) it else it.copy(live = false, v = if (it.v == "Running") "Ran" else it.v, m = it.m ?: fmtSeconds(Math.round(ev.s * 10) / 10.0))
                                },
                                tl = t.tl + Span(st.k.name.lowercase(), t0, t0 + ev.s, "${ev.step.v} ${st.o}"),
                            )
                        }
                    }
                    is Sim.Answer -> editTurn(chatId) { it.copy(a = it.a + ev.blocks) }
                    is Sim.AskS -> {
                        if (ch.alwaysAllow) continue
                        editTurn(chatId) { it.copy(ask = ev.ask) }
                        editChat(chatId) { it.copy(st = ChatState.APPROVAL) }
                        sync()
                        return@schedule
                    }
                }
            }
            editTurn(chatId) { it.copy(worked = Math.round(elapsed(it) * 10) / 10.0, live = null) }
            editChat(chatId) { it.copy(st = ChatState.DONE, tm = nowLabel) }
            chat(chatId)?.let(finished)
            sync()
        }
    }

    private fun genericScript(ch: Chat, text: String): List<Sim> {
        val c = computer(ch.c)
        val folder = ch.f?.let { workspace.node(ch.c, it.split("/")) }
        val kids = folder?.kids ?: workspace.rootFolders(ch.c)
        val files = kids.count { !it.isFolder }
        val dirs = kids.count { it.isFolder }
        val listing = kids.joinToString("\n") { if (it.isFolder) "${it.n}/" else it.n }
        return listOf(
            Sim.Think(1.4),
            Sim.StepS(Step(StepKind.EXPLORE, "Listed", "/" + (ch.f ?: "~")), 0.5),
            Sim.StepS(Step(StepKind.RUN, "Ran", "ls", out = listing.ifEmpty { "(empty)" }), 0.9),
            Sim.Think(1.2),
            Sim.Answer(listOf(
                Block("p", "收到：「$text」"),
                Block("p", "我在 **${c?.name ?: ""}** 的 `${ch.folderName}` 里看了一下：$files 个文件、$dirs 个文件夹。接下来从哪个开始？"),
            )),
        )
    }

    /** The sample's working chat finishes its build; Codex keeps waiting for you. */
    fun start() {
        for (ch in directory.chats.filter { it.st == ChatState.WORKING }) {
            val total = ch.turns.last().total ?: 60.0
            editTurn(ch.id) { it.copy(startedAt = System.currentTimeMillis() - (total * 1000).toLong()) }
            schedule(ch.id) {
                delay(14_000)
                val cur = chat(ch.id) ?: return@schedule
                if (cur.st != ChatState.WORKING) return@schedule
                editTurn(ch.id) { t ->
                    val i = t.steps.indexOfLast { it.live }
                    if (i < 0) t else t.copy(steps = t.steps.mapIndexed { j, s ->
                        if (j != i) s else s.copy(live = false, v = "Ran", m = "${(elapsed(t) - 24).toInt()} s",
                            out = "vite v6.0.3 building for production…\n✓ 38 modules transformed.\ndist/index.html   1.2 kB\n✓ built in 2.1 s")
                    })
                }
                run(ch.id, listOf(
                    Sim.Think(3.0),
                    Sim.Answer(listOf(Block("p", "网页做好了：`健身/我的健身.html` 现在按周画出训练量，最近 8 周从 **40 kg** 涨到 **82 kg**。打开 Files 里的这个文件就能看。"))),
                ))
            }
        }
    }
}
