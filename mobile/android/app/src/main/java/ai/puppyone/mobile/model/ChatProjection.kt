package ai.puppyone.mobile.model

import uniffi.po_mobile.ApprovalInfo
import uniffi.po_mobile.ChatProgress
import uniffi.po_mobile.ChatUpdate
import uniffi.po_mobile.OutgoingInfo
import uniffi.po_mobile.TurnInfo

/** The values to apply on the main thread. A read never captures the user's
 * mutable draft or directory metadata while waiting for the next revision. */
internal data class ChatSnapshot(
    val turns: List<Turn>,
    val state: ChatState,
    val session: String?,
    val title: String?,
    val approvalId: String?,
    val readOnly: Boolean,
    val needsAnswer: Boolean,
    val error: String?,
    val activityRowId: String? = null,
    val loading: Boolean = false,
) {
    fun applyTo(chat: Chat): Chat {
        if (session != null && (session.isBlank() || chat.sessionId != null && session != chat.sessionId)) return chat
        if (chat.directoryOnly && loading && approvalId == null && error == null && state == ChatState.DONE) return chat
        return chat.copy(
            turns = turns,
            st = state,
            approvalId = approvalId,
            activityRowId = activityRowId,
            sessionId = chat.sessionId ?: session,
            t = title?.takeIf { it.isNotBlank() } ?: chat.t,
            readOnly = readOnly,
            needsAnswer = needsAnswer,
            error = error,
            directoryOnly = false,
        )
    }
}

/** One cache per handle, confined to the serial reader. Only undecorated
 * rows are cached. The outgoing row and the approval can change independently. */
internal class ChatProjection {
    private val turns = mutableMapOf<String, Turn>()
    private var outgoing: Turn? = null
    var revision: ULong = 0uL
        private set

    fun apply(patch: ChatUpdate): ChatSnapshot {
        val info = patch.info
        val rows = merge(patch.reset, patch.order, info.turns, info.outgoing, info.approval)
        revision = patch.revision
        val state = when (info.progress) {
            ChatProgress.IDLE -> ChatState.DONE
            ChatProgress.WORKING, ChatProgress.QUESTION -> ChatState.WORKING
            ChatProgress.APPROVAL -> ChatState.APPROVAL
            ChatProgress.QUEUED -> ChatState.QUEUED
        }
        return ChatSnapshot(rows, state, info.sessionId, info.title, info.approval?.actionId,
            info.readOnly, info.progress == ChatProgress.QUESTION, info.error, info.activityRowId, info.loading)
    }

    internal fun merge(
        reset: Boolean, order: List<String>, changed: List<TurnInfo>,
        pending: OutgoingInfo?, approval: ApprovalInfo?,
    ): List<Turn> {
        if (reset) turns.clear()
        for (row in changed) turns[row.id] = Turn.of(row)
        if (turns.size != order.size) turns.keys.retainAll(order.toSet())
        outgoing = pending?.let { item ->
            outgoing?.takeIf { it.id == item.id }?.copy(u = item.prompt, delivery = item.delivery, retryId = item.retryId)
                ?: Turn(item.prompt, id = item.id, delivery = item.delivery, retryId = item.retryId)
        }
        return buildList(order.size + 1) {
            for (id in order) {
                val row = turns.getValue(id)
                if (approval != null && id == approval.turnId) {
                    add(row.copy(ask = Ask(
                        approval.command ?: approval.title,
                        approval.reason ?: approval.cwd?.let { "In $it" } ?: approval.title,
                        ApprovalActions(approval.canAllowOnce, approval.canAllowAlways,
                            approval.canDeny, approval.resolving),
                    )))
                } else add(row)
            }
            outgoing?.let { add(it) }
        }
    }
}
