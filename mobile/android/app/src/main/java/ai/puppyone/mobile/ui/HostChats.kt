package ai.puppyone.mobile.ui

import ai.puppyone.mobile.model.Computer
import ai.puppyone.mobile.model.Store
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

@Composable
internal fun HostChats(store: Store, computer: Computer) {
    val scope = rememberCoroutineScope()
    var loading by remember(computer.id, computer.registration) { mutableStateOf<String?>(null) }
    var error by remember(computer.id, computer.registration) { mutableStateOf<String?>(null) }
    Column {
        computer.folders.forEach { folder ->
            TextButton(enabled = loading == null, onClick = {
                loading = folder
                error = null
                scope.launch {
                    try { store.loadHostChats(computer, folder) }
                    catch (cancel: CancellationException) { throw cancel }
                    catch (e: Exception) { error = e.message ?: "Could not read chats." }
                    finally { loading = null }
                }
            }) {
                val label = computer.folderLabels[folder] ?: folder
                Text(if (loading == folder) "Loading chats…" else "Load chats from $label")
            }
        }
        error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        store.chats.filter { it.c == computer.id }.forEach { ChatItem(store, it) }
    }
}
