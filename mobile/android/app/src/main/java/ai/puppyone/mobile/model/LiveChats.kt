package ai.puppyone.mobile.model

import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.po_mobile.ApprovalDecision
import uniffi.po_mobile.LiveChatInterface
import uniffi.po_mobile.Mobile
import uniffi.po_mobile.ServerAgentChoice

internal fun interface ChatConnector {
    fun connect(source: Computer, row: Chat, refresh: () -> Unit): LiveChatInterface
}

internal class NativeChatConnector(
    private val service: () -> Mobile?,
    private val personal: PersonalDirectory,
) : ChatConnector {
    override fun connect(source: Computer, row: Chat, refresh: () -> Unit): LiveChatInterface {
        val core = checkNotNull(service())
        val target = requireNotNull(source.target)
        val events = ChatListener(refresh)
        return if (source.personal) {
            val folder = personal.grant(target, row.f, row.admission, agent = true)
            val choice = ServerAgentChoice(row.a, row.model, row.effort, row.serverMode)
            folder.openChat(row.sessionId, choice, events)
        } else {
            val cliId = row.a.takeIf { it != Agent.PUPPY.key }
            core.openChat(target, row.sessionId, cliId, row.model, row.effort, events)
        }
    }
}

/** One reader per visible or still working session. Host callbacks from
 * a retired reader cannot refresh a subsequent visit to the same row. */
internal class LiveChats(
    private val scope: CoroutineScope,
    private val directory: WorkspaceDirectory,
    private val connector: ChatConnector,
    private val agents: CloudAgents,
    private val active: () -> Boolean,
    private val sync: () -> Unit,
    private val finished: (Chat) -> Unit,
    private val dispatcher: CoroutineDispatcher = Dispatchers.Default,
) : ChatCommands {
    private class Visit(val token: Any, val reader: ChatReader, var retiring: Boolean = false)
    private val visits = mutableMapOf<String, Visit>()
    val openIds: Set<String> get() = visits.keys

    fun open(id: String) {
        if (!active()) return
        val (source, row) = directory.resolve(id) ?: return
        visits[id]?.let { it.retiring = false; return }
        val token = Any()
        fun current() = active() && visits[id]?.token === token
        val live = try {
            connector.connect(source, row) {
                if (current()) visits[id]?.reader?.refresh()
            }
        } catch (failure: Exception) {
            directory.edit(id) { it.copy(error = failure.message) }
            return
        }
        val reader = ChatReader(scope, live, dispatcher) { snapshot ->
            if (current()) apply(id, snapshot)
        }
        visits[id] = Visit(token, reader)
        reader.refresh()
    }

    /** A chat can still finish or ask for permission after the page disappears. */
    fun close(id: String) {
        val visit = visits[id] ?: return
        when (directory.chat(id)?.st) {
            ChatState.WORKING, ChatState.APPROVAL, ChatState.QUEUED -> visit.retiring = true
            else -> visits.remove(id)?.reader?.leave()
        }
    }

    override fun retire(ids: Set<String>) {
        for (id in ids) visits.remove(id)?.reader?.leave()
    }

    fun clear() = retire(openIds.toSet())

    fun reload() {
        if (!active()) return
        for (id in openIds.toList()) {
            val (_, row) = directory.resolve(id) ?: continue
            if (row.sessionId == null || row.st == ChatState.DRAFT) continue
            val live = visits[id]?.reader?.live ?: continue
            if (!live.refreshHistory() && row.st == ChatState.DONE && row.error == null) {
                close(id)
                open(id)
            }
        }
    }

    private fun apply(id: String, snapshot: ChatSnapshot) {
        val (_, row) = directory.resolve(id) ?: return
        val next = snapshot.applyTo(row)
        directory.edit(id) { next }
        if (next.st == ChatState.DONE && visits[id]?.retiring == true) close(id)
        sync()
        if (row.st == ChatState.WORKING && next.st == ChatState.DONE && next.error == null) finished(next)
    }

    private fun canWrite(id: String) = active() && directory.resolve(id, writing = true) != null

    override fun send(chatId: String, text: String, attachments: List<String>): Boolean {
        if (!canWrite(chatId)) return false
        if (attachments.isNotEmpty()) {
            directory.edit(chatId) { it.copy(error = "Attachments are not supported.") }
            return false
        }
        open(chatId)
        val reader = visits[chatId]?.reader ?: return false
        return try {
            reader.live.send(text)
            directory.edit(chatId) { row ->
                val title = if (row.turns.isEmpty() || row.t == "New chat") text.take(40) else row.t
                row.copy(t = title, updated = System.currentTimeMillis(), tm = "Now", error = null)
            }
            true
        } catch (failure: Exception) {
            directory.edit(chatId) { it.copy(error = failure.message ?: "Couldn’t send.") }
            false
        } finally {
            reader.refresh()
        }
    }

    fun retryRefused(id: String, request: String) {
        if (!canWrite(id)) return
        val reader = visits[id]?.reader ?: return
        try {
            reader.live.retryRefused(request)
            reader.refresh()
        } catch (failure: Exception) {
            directory.edit(id) { it.copy(error = failure.message ?: "Couldn’t send.") }
        }
    }

    override fun stop(chatId: String) {
        if (!canWrite(chatId)) return
        val reader = visits[chatId]?.reader ?: return
        reader.live.stop()
        reader.refresh()
    }

    override fun decide(chatId: String, decision: Decision, requestId: String?) {
        if (!canWrite(chatId)) return
        val row = directory.chat(chatId) ?: return
        val request = requestId?.takeIf { it == row.approvalId } ?: return
        if (row.approvalActions?.permits(decision) != true) return
        val reader = visits[chatId]?.reader ?: return
        reader.live.approve(request, when (decision) {
            Decision.ONCE -> ApprovalDecision.ONCE
            Decision.ALWAYS -> ApprovalDecision.ALWAYS
            Decision.DENY -> ApprovalDecision.DENY
        })
        reader.refresh()
    }

    override fun setAgent(id: String, agent: Agent, model: String?, effort: String?) {
        if (!canWrite(id)) return
        val target = directory.resolve(id, writing = true)?.first?.target ?: return
        val cliId = agent.key.takeIf { it != Agent.PUPPY.key }
        open(id)
        if (visits[id]?.reader?.live?.choose(cliId, model, effort) != true) return
        directory.edit(id) { it.copy(a = agent.key, model = model, effort = effort) }
        agents.select(target, cliId, model, effort)
    }
}

/** Exactly one reader per live handle. Calls from a busy stream collapse into
 * one follow-up; cancelling the job prevents a retired read touching the store. */
private class ChatReader(
    scope: CoroutineScope,
    val live: LiveChatInterface,
    dispatcher: CoroutineDispatcher,
    apply: (ChatSnapshot) -> Unit,
) {
    private val changes = Channel<Unit>(Channel.CONFLATED)
    private val worker = scope.launch {
        val projection = ChatProjection()
        for (ignored in changes) {
            val snapshot = withContext(dispatcher) {
                projection.apply(live.readUpdate(projection.revision))
            }
            apply(snapshot)
            delay(50)
        }
    }

    fun refresh() { changes.trySend(Unit) }
    fun leave() {
        if (!changes.close()) return
        worker.cancel()
        // Rust cancels immediately. Release the native wrapper once an
        // in-progress read has returned from the background dispatcher.
        try { live.leave() } finally {
            worker.invokeOnCompletion { (live as? AutoCloseable)?.close() }
        }
    }
}
