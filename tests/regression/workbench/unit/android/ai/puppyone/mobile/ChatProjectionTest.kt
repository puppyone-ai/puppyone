package ai.puppyone.mobile

import ai.puppyone.mobile.model.Chat
import ai.puppyone.mobile.model.ChatProjection
import ai.puppyone.mobile.model.ChatSnapshot
import ai.puppyone.mobile.model.ChatState
import ai.puppyone.mobile.model.Decision
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import uniffi.po_mobile.ApprovalInfo
import uniffi.po_mobile.MessageDelivery
import uniffi.po_mobile.OutgoingInfo
import uniffi.po_mobile.TurnInfo

class ChatProjectionTest {
    @Test
    fun sameTextDifferentSubmissionsAndApprovalOnlyPatches() {
        val fixture = JSONObject(checkNotNull(javaClass.getResourceAsStream("/mobile-chat.json"))
            .bufferedReader().use { it.readText() })
        val rows = fixture.getJSONArray("turns").let { turns ->
            List(turns.length()) { index ->
                val t = turns.getJSONObject(index)
                TurnInfo(
                    id = t.getString("id"), prompt = t.getString("prompt"), sender = null, steps = emptyList(),
                    answer = "", answerBlocks = emptyList(), running = t.getBoolean("running"),
                    queued = t.getBoolean("queued"), status = "", startedAtMs = null, durationMs = null,
                )
            }
        }
        val a = fixture.getJSONObject("approval")
        val approval = ApprovalInfo(
            turnId = a.getString("turnId"), actionId = a.getString("actionId"), title = a.getString("title"),
            command = null, reason = null, cwd = null, resolving = a.getBoolean("resolving"),
            canAllowOnce = a.getBoolean("canAllowOnce"), canAllowAlways = a.getBoolean("canAllowAlways"),
            canDeny = a.getBoolean("canDeny"),
        )
        val out = fixture.getJSONObject("outgoing")
        val pending = OutgoingInfo(out.getString("id"), out.getString("prompt"), MessageDelivery.SENDING, null)
        val projection = ChatProjection()
        val order = rows.map { it.id }
        val initial = projection.merge(true, order, rows, pending, approval)
        val expected = fixture.getJSONArray("expectedRowIds")
        assertEquals(List(expected.length()) { expected.getString(it) }, initial.map { it.id })
        assertTrue(initial[1].queued)
        assertNull(initial[1].live)
        assertNull(initial[1].ask)
        assertNull(initial.last().ask)
        val chat = Chat("local", "pc", null, "codex", null, "title", "", ChatState.APPROVAL, initial,
            approvalId = approval.actionId, activityRowId = fixture.getString("activityRowId"))
        assertEquals(approval.title, chat.activityTurn?.ask?.cmd)
        assertNull(chat.copy(readOnly = true).approvalActions)
        assertNull(chat.copy(activityRowId = null).activityTurn)
        assertNull(chat.copy(activityRowId = "missing").activityTurn)
        val summary = chat.copy(approvalId = null, directoryOnly = true)
        assertNull(summary.approvalActions)
        assertNull(summary.activityTurn)
        val loading = ChatSnapshot(emptyList(), ChatState.DONE, null, null, null, false, false, null, loading = true)
        assertSame(summary, loading.applyTo(summary))
        assertEquals(false, chat.approvalActions?.permits(Decision.ALWAYS))
        assertEquals(true, chat.approvalActions?.permits(Decision.DENY))

        val patch = projection.merge(false, order.reversed(), emptyList(), pending, approval.copy(resolving = true))
        assertEquals(initial.last().key, patch.last().key)
        assertNull(patch.first().ask)
        val changed = loading.copy(loading = false, activityRowId = approval.turnId, approvalId = approval.actionId,
            turns = patch, state = ChatState.APPROVAL).applyTo(summary)
        assertEquals(approval.title, changed.activityTurn?.ask?.cmd)
        assertFalse(changed.directoryOnly)
        assertEquals(false, patch[1].ask?.actions?.permits(Decision.ONCE))
        val clear = projection.merge(false, order, emptyList(), null, null)
        assertEquals(order, clear.map { it.id })
        assertNull(clear.first().ask)
        assertSame(initial[1], clear[1])
        val deleted = projection.merge(false, order.drop(1), emptyList(), null, approval)
        assertNull(deleted.single().ask)
        assertTrue(projection.merge(true, emptyList(), emptyList(), null, null).isEmpty())
    }
}
