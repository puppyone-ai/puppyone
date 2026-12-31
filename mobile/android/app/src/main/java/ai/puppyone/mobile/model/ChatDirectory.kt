package ai.puppyone.mobile.model

import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import uniffi.po_mobile.DirectoryStatus
import uniffi.po_mobile.ListedSession
import uniffi.po_mobile.PersonalChatProject
import uniffi.po_mobile.PersonalHistoryPage
import uniffi.po_mobile.SessionAnchor
import uniffi.po_mobile.SessionInfo
import uniffi.po_mobile.SessionPlacement
import uniffi.po_mobile.reconcileChatDirectory

/** UI state scoped to one local chat. Contents never cross the directory bridge. */
class ReplyDraft {
    val text = mutableStateOf("")
    val attachments = mutableStateListOf<String>()
    val pending get() = text.value.isNotEmpty() || attachments.isNotEmpty()
}

internal data class ChatPage(
    val rows: List<SessionInfo>,
    val status: DirectoryStatus,
    val folder: String? = null,
    val projects: List<PersonalChatProject> = emptyList(),
    val primaryCount: Int = rows.size,
) {
    companion object {
        fun personal(folder: String, page: PersonalHistoryPage?) = if (page == null) {
            ChatPage(emptyList(), DirectoryStatus.DENIED, folder)
        } else {
            ChatPage(page.rows + page.historyOnly,
                if (page.complete) DirectoryStatus.COMPLETE else DirectoryStatus.PARTIAL,
                folder, page.projects, page.rows.size)
        }
    }

    fun contains(computer: Computer, chat: Chat) =
        chat.c == computer.id && (folder == null || chat.f == folder)

    fun merge(computer: Computer, scoped: List<Chat>, open: Set<String>, drafts: Map<String, ReplyDraft>): List<Chat> {
        val admission = computer.chatAdmission(folder) ?: return emptyList()
        val previous = scoped.map {
            SessionAnchor(it.id, it.admission, it.sessionId, it.id in open, drafts[it.id]?.pending == true)
        }
        val plan = reconcileChatDirectory(computer.id, admission, previous,
            rows.map { ListedSession(it.computerId, it.id) }, status)
        return project(admission, scoped, plan)
    }

    /** Rust owns identity and eviction. Preserve the open handle's transcript and controls. */
    fun project(admission: String, scoped: List<Chat>, plan: List<SessionPlacement>): List<Chat> {
        val byId = scoped.associateBy { it.id }
        val membership = buildMap {
            projects.forEachIndexed { rank, project ->
                project.sessions.forEachIndexed { position, id ->
                    put(id, ServerProject(project.id, project.name, rank, position))
                }
            }
        }
        return plan.map { placement ->
            val old = byId[placement.localId]
            val index = placement.index?.toInt() ?: return@map requireNotNull(old)
            val row = rows[index]
            val summary = Chat.of(row, placement.localId, admission, folder)
            val next = when {
                old == null -> summary
                placement.open -> old.copy(t = old.t.ifEmpty { summary.t })
                else -> old.copy(t = summary.t, a = summary.a, st = summary.st,
                    approvalId = null, activityRowId = null, needsAnswer = false, directoryOnly = true)
            }
            next.copy(updated = summary.updated, tm = summary.tm.ifEmpty { next.tm },
                owner = summary.owner, shared = summary.shared,
                serverProject = membership[row.id], historyOnly = index >= primaryCount)
        }
    }
}
