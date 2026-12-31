package ai.puppyone.mobile.ui

import ai.puppyone.mobile.model.Computer
import ai.puppyone.mobile.model.Store
import ai.puppyone.mobile.model.historyLocations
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

/** Only the visible computer opens history channels. Reading a grant does not select it for sending. */
@Composable
internal fun ServerChats(store: Store, computer: Computer, padding: PaddingValues) {
    val locations = computer.historyLocations
    val history = store.history
    val chats = store.chatsOn(computer.id)
    var refresh by remember(computer.id, computer.target, locations) { mutableStateOf(0) }
    val owner = LocalLifecycleOwner.current
    LaunchedEffect(owner, store, computer.id, computer.target, locations, refresh) {
        owner.lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            store.followChatHistory(computer.id, locations)
        }
    }
    val loading = history.loading
    val failure = history.failure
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
