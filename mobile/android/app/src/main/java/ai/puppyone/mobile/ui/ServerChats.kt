package ai.puppyone.mobile.ui

import ai.puppyone.mobile.model.Computer
import ai.puppyone.mobile.model.Store
import ai.puppyone.mobile.model.serverGroups
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import uniffi.po_mobile.MobileException

/** Only the visible computer opens history channels. Reading a grant does not select it for sending. */
@Composable
internal fun ServerChats(store: Store, computer: Computer, padding: PaddingValues) {
    val folders = computer.folders.distinct().sorted().filter { computer.canSend(it) }
    val chats = store.chatsOn(computer.id)
    val admissions = folders.map { computer.chatAdmission(it) }
    var refresh by remember(computer.id, computer.registration) { mutableStateOf(0) }
    var loading by remember(computer.id, computer.target, admissions, folders) { mutableStateOf(folders.isNotEmpty()) }
    var failure by remember(computer.id, computer.target, admissions, folders) { mutableStateOf<String?>(null) }
    val owner = LocalLifecycleOwner.current
    LaunchedEffect(owner, computer.id, computer.target, admissions, folders, refresh) {
        if (folders.isEmpty()) return@LaunchedEffect
        owner.lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            loading = true
            while (true) {
                var issue: String? = null
                // Exactly one grant at a time; a failed page never replaces cached groups.
                for (folder in folders) {
                    currentCoroutineContext().ensureActive()
                    try { store.loadServerChats(computer, folder) }
                    catch (cancel: CancellationException) { throw cancel }
                    catch (e: Exception) {
                        if (issue == null) issue = when (e) {
                            is MobileException.DirectoryDenied -> e.reason
                            is MobileException.Failed -> e.reason
                            else -> "Couldn’t load chat groups."
                        }
                    }
                }
                currentCoroutineContext().ensureActive()
                failure = issue
                loading = false
                delay(30_000)
            }
        }
    }
    PullToRefreshBox(isRefreshing = loading && refresh > 0, onRefresh = {
        if (!loading) { store.reload(); refresh++ }
    }) {
        LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
            when {
                loading && refresh == 0 -> item { LinearProgressIndicator() }
                !computer.status.isUp -> item { Text("Computer offline", Modifier.padding(16.dp)) }
                failure != null && !loading -> item { TextButton({ refresh++ }) { Text("$failure Retry") } }
                !loading && chats.isEmpty() -> item { Text("No chats yet", Modifier.padding(16.dp)) }
            }
            for (group in chats.serverGroups()) {
                val project = group.first().serverProject
                if (project != null) {
                    item { Text(project.name.ifBlank { "Chats" }, Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) }
                }
                items(group, key = { it.id }) { ChatItem(store, it, dim = !computer.status.isUp) }
            }
        }
    }
}
