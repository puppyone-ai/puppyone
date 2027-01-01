package ai.puppyone.mobile.model

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import uniffi.po_mobile.AppearanceSuggestions
import uniffi.po_mobile.CreationIntent
import uniffi.po_mobile.CreationProblem
import uniffi.po_mobile.MobileException

/** Owned by one visit to the form, including configuration changes. The
 * selected organization is pinned before calling the asynchronous service. */
internal class ComputerCreation {
    var selected by mutableStateOf<String?>(null)
        private set
    var busy by mutableStateOf(false)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    private var problem by mutableStateOf<CreationProblem?>(null)
    val full get() = problem == CreationProblem.PROJECT_LIMIT_REACHED
    private var held: CreationIntent? = null
    private var computers = emptySet<String>()

    // A background directory refresh or rotation must not rename a held retry.
    private var initial: AppearanceSuggestions? = null
    fun suggestions(catalog: ShapeCatalog, computers: List<Computer>): AppearanceSuggestions =
        initial ?: catalog.suggestions(computers).also { initial = it }

    fun select(organization: String) {
        if (busy || selected == organization) return
        selected = organization
        held = null
        clearError()
    }

    fun directoryChanged(available: Boolean, current: Set<String>) {
        if (!busy && (!available || (full && !current.containsAll(computers)))) clearError()
        computers = current
    }

    private fun clearError() {
        error = null
        problem = null
    }

    suspend fun submit(
        prepare: (CreationIntent?) -> CreationIntent,
        current: () -> Boolean,
        create: suspend (CreationIntent) -> String,
        created: (String) -> Unit,
    ) {
        if (busy || full || !current()) return
        busy = true
        clearError()
        try {
            val intent = prepare(held)
            selected = intent.organizationId
            held = intent
            val id = create(intent)
            if (current()) {
                held = null
                created(id)
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: MobileException.Creation) {
            if (current()) {
                problem = e.problem
                error = e.reason
            }
        } catch (e: Exception) {
            if (current()) error = e.message ?: "Could not create computer. Try again."
        } finally {
            busy = false
        }
    }
}
