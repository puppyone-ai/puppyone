package ai.puppyone.mobile.model

import androidx.compose.runtime.mutableStateListOf

/** Native rows and unsent composer text. Rust plans directory membership.
 * A local row has no authority over its transport or its host. */
internal class WorkspaceDirectory(
    initialComputers: List<Computer> = emptyList(),
    initialChats: List<Chat> = emptyList(),
) {
    val computers = mutableStateListOf<Computer>().apply { addAll(initialComputers) }
    val chats = mutableStateListOf<Chat>().apply { addAll(initialChats) }
    private val drafts = mutableMapOf<String, ReplyDraft>()

    fun computer(id: String) = computers.firstOrNull { it.id == id }
    fun chat(id: String) = chats.firstOrNull { it.id == id }
    fun draft(id: String) = drafts.getOrPut(id, ::ReplyDraft)

    fun edit(id: String, update: (Chat) -> Chat) {
        val index = chats.indexOfFirst { it.id == id }
        if (index >= 0) chats[index] = update(chats[index])
    }

    /** Validate a displayed action again just before asking the live session. */
    fun resolve(id: String, writing: Boolean = false): Pair<Computer, Chat>? {
        val row = chat(id) ?: return null
        val source = computer(row.c) ?: return null
        if (source.chatAdmission(row.f) != row.admission) return null
        if (writing && (row.teammate || !source.canSend(row.f))) return null
        return source to row
    }

    fun merge(c: Computer, page: ChatPage, open: Set<String>): Set<String> {
        val (scoped, other) = chats.partition { page.contains(c, it) }
        val merged = page.merge(c, scoped, open, drafts)
        val removed = scoped.map { it.id }.toSet() - merged.map { it.id }.toSet()
        val next = (other + merged).sortedByDescending { it.updated ?: Long.MAX_VALUE }
        if (chats != next) {
            chats.clear()
            chats.addAll(next)
        }
        return removed
    }

    fun retire(ids: Set<String>) {
        drafts.keys.removeAll(ids)
        chats.removeAll { it.id in ids }
    }

    fun clear() {
        computers.clear()
        chats.clear()
        drafts.clear()
    }

    fun newChat(
        source: Computer, folder: String?, agent: Agent, model: String?, text: String,
        effort: String? = null, mode: String? = null, commands: ChatCommands,
    ): String? {
        val cid = source.id
        val admission = source.chatAdmission(folder) ?: return null
        val current = computer(cid) ?: return null
        if (current.target != source.target || current.registration != source.registration ||
            current.chatAdmission(folder) != admission) return null
        val id = java.util.UUID.randomUUID().toString()
        chats.add(0, Chat(id, cid, folder, agent.key, model, if (text.isEmpty()) "New chat" else text.take(28),
            "Now", ChatState.DRAFT, emptyList(), effort = effort, serverMode = mode, admission = admission))
        if (text.isNotEmpty() && !commands.send(id, text, emptyList())) {
            commands.retire(setOf(id))
            chats.removeAll { it.id == id }
            return null
        }
        return id
    }
}

/** Commands dispatched to exactly one implementation at app composition. */
internal interface ChatCommands {
    fun send(chatId: String, text: String, attachments: List<String>): Boolean
    fun stop(chatId: String)
    fun decide(chatId: String, decision: Decision, requestId: String?)
    fun setAgent(id: String, agent: Agent, model: String?, effort: String?)
    fun retire(ids: Set<String>)
}
