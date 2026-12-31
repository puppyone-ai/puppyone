package ai.puppyone.mobile.model

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** Native registration lifecycle. FCM may return a token before authentication
 * or in the middle of sign-out. The bridge scopes operations to a login and
 * owns network deadlines, device identity and server-side ordering. */
internal class PushDelivery(
    private val scope: CoroutineScope,
    private val update: suspend (token: String, approvals: Boolean, finished: Boolean) -> Boolean,
    private val changed: () -> Unit,
) {
    private data class Request(val token: String, val approvals: Boolean, val finished: Boolean)
    private var token: String? = null
    private var inFlight: Request? = null
    private var registered: Request? = null
    private var revision = 0L
    var signingOut by mutableStateOf(false)
        private set
    val ready get() = registered != null

    fun sync(newToken: String?, signedIn: Boolean, approvals: Boolean, finished: Boolean) {
        if (!newToken.isNullOrBlank()) token = newToken
        if (!signedIn || signingOut) return
        val request = Request(token ?: return, approvals, finished)
        if (inFlight == request) return
        val current = ++revision
        if (registered != request) registered = null
        inFlight = request
        scope.launch {
            if (current != revision) return@launch
            val accepted = try {
                submit(request)
            } finally {
                if (current == revision) inFlight = null
            }
            if (current != revision) return@launch
            registered = request.takeIf { accepted && (approvals || finished) }
            changed()
        }
    }

    private suspend fun submit(request: Request) = try {
        update(request.token, request.approvals, request.finished)
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (_: Exception) {
        // Keep local notifications available when registration fails.
        false
    }

    /** A late withdrawal must never sign out a different login. */
    fun signOut(finish: () -> Unit) {
        if (signingOut) return
        signingOut = true
        registered = null
        inFlight = null
        val current = ++revision
        val previous = token ?: return finish()
        scope.launch {
            if (current != revision) return@launch
            try {
                submit(Request(previous, false, false))
            } finally {
                if (current == revision) finish()
            }
        }
    }

    fun reset() {
        revision++
        signingOut = false
        registered = null
        inFlight = null
        // The token belongs to the installation. A new account must register
        // it again, including the latest system permission decision.
    }
}
