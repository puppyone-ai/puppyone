package ai.puppyone.mobile.ui

import ai.puppyone.mobile.model.Computer
import ai.puppyone.mobile.model.Store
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
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive

/** Only the visible computer opens history channels. Reading a grant does not select it for sending. */
@Composable
internal fun HostChats(store: Store, computer: Computer, padding: PaddingValues) {
    val folders = computer.folders.distinct().sorted().filter { computer.canSend(it) }
    val chats = store.chatsOn(computer.id)
    var refresh by remember(computer.id, computer.registration) { mutableStateOf(0) }
    var loading by remember(computer.id, computer.registration, folders) { mutableStateOf(folders.isNotEmpty()) }
    var failed by remember(computer.id, computer.registration, folders) { mutableStateOf(false) }
    LaunchedEffect(computer.id, computer.registration, folders, refresh) {
        loading = folders.isNotEmpty()
        failed = false
        // Limit a machine to one outstanding history request and merge each page as it arrives.
        for (folder in folders) {
            currentCoroutineContext().ensureActive()
            try { store.loadHostChats(computer, folder) }
            catch (cancel: CancellationException) { throw cancel }
            catch (_: Exception) { failed = true }
        }
        currentCoroutineContext().ensureActive()
        loading = false
    }
    PullToRefreshBox(isRefreshing = loading && refresh > 0, onRefresh = {
        if (!loading) { store.reload(); refresh++ }
    }) {
        LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
            when {
                loading && refresh == 0 -> item { LinearProgressIndicator() }
                !computer.status.isUp -> item { Text("Computer offline", Modifier.padding(16.dp)) }
                failed && !loading -> item { TextButton({ refresh++ }) { Text("Couldn’t load all chats. Retry") } }
                !loading && chats.isEmpty() -> item { Text("No chats yet", Modifier.padding(16.dp)) }
            }
            items(chats, key = { it.id }) { ChatItem(store, it, dim = !computer.status.isUp) }
        }
    }
}
