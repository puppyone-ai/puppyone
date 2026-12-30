package ai.puppyone.mobile.ui

import ai.puppyone.mobile.R
import ai.puppyone.mobile.model.Store
import android.content.ClipData
import android.content.ClipboardManager
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import uniffi.po_mobile.AgentStatusAction
import uniffi.po_mobile.AgentStatusInfo
import uniffi.po_mobile.AgentStatusTone

/** Displays core's `CloudStatusRow` (`AgentStatusInfo`) for a selected Personal BYO CLI. */
@Composable
fun AgentSetupCard(store: Store, computerId: String, status: AgentStatusInfo, modifier: Modifier = Modifier) {
    val code = status.code?.takeIf { it.isNotBlank() }
    if (code != null) {
        DeviceCodeCard(store, computerId, status, code, modifier)
    } else {
        StatusRowCard(store, computerId, status, modifier)
    }
}

@Composable
private fun DeviceCodeCard(
    store: Store,
    computerId: String,
    status: AgentStatusInfo,
    code: String,
    modifier: Modifier,
) {
    val ctx = LocalContext.current
    var copied by remember(code) { mutableStateOf(false) }
    LaunchedEffect(copied) {
        if (copied) {
            delay(2000)
            copied = false
        }
    }

    Surface(
        shape = RoundedCornerShape(20.dp),
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        modifier = modifier.fillMaxWidth(),
    ) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Spinner(14.dp)
                Text(status.text, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium, modifier = Modifier.weight(1f))
                TextButton({ store.cloudAgents.cancelSignIn(computerId) }) { Text("Cancel") }
            }
            Text(
                code,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.SemiBold,
                fontSize = 20.sp,
                modifier = Modifier
                    .fillMaxWidth()
                    .background(MaterialTheme.colorScheme.surfaceContainerHighest, RoundedCornerShape(12.dp))
                    .padding(horizontal = 12.dp, vertical = 10.dp),
            )
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                OutlinedButton(
                    onClick = {
                        ctx.getSystemService(ClipboardManager::class.java)
                            ?.setPrimaryClip(ClipData.newPlainText("PuppyOne sign-in code", code))
                        copied = true
                    },
                    modifier = Modifier.weight(1f),
                ) {
                    Sym(if (copied) R.drawable.ms_check else R.drawable.ms_content_copy, 16.dp)
                    Spacer(Modifier.width(6.dp))
                    Text(if (copied) "Copied" else "Copy code")
                }
                if (status.authUrl != null || status.actions.any { it is AgentStatusAction.Reopen }) {
                    Button(
                        onClick = { store.cloudAgents.reopenSignIn(computerId) },
                        modifier = Modifier.weight(1f),
                    ) {
                        Text("Open page")
                    }
                }
            }
            status.hint?.takeIf { it.isNotBlank() }?.let {
                Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

@Composable
private fun StatusRowCard(
    store: Store,
    computerId: String,
    status: AgentStatusInfo,
    modifier: Modifier,
) {
    val ctx = LocalContext.current
    Surface(
        shape = RoundedCornerShape(18.dp),
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        modifier = modifier.fillMaxWidth(),
    ) {
        Column(Modifier.padding(horizontal = 14.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                when (status.tone) {
                    AgentStatusTone.BUSY -> Spinner(14.dp)
                    AgentStatusTone.FAILED -> Box(Modifier.size(8.dp).background(MaterialTheme.colorScheme.error, CircleShape))
                    AgentStatusTone.WAITING -> {}
                }
                Column(Modifier.weight(1f)) {
                    Text(status.text, style = MaterialTheme.typography.bodySmall, fontWeight = FontWeight.Medium)
                    status.hint?.takeIf { it.isNotBlank() }?.let {
                        Text(it, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
                status.elapsedSecs?.let { secs ->
                    Text(
                        formatElapsed(secs),
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            if (status.actions.isNotEmpty()) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    status.actions.forEach { action ->
                        when (action) {
                            is AgentStatusAction.SignIn -> Button({ store.cloudAgents.requestSignIn(computerId, status.cliId) }) {
                                Text(action.label)
                            }
                            is AgentStatusAction.Copy -> OutlinedButton({
                                status.code?.let { code ->
                                    ctx.getSystemService(ClipboardManager::class.java)
                                        ?.setPrimaryClip(ClipData.newPlainText("PuppyOne sign-in code", code))
                                }
                            }) { Text("Copy") }
                            is AgentStatusAction.Reopen -> OutlinedButton({ store.cloudAgents.reopenSignIn(computerId) }) {
                                Text("Open page")
                            }
                            is AgentStatusAction.Retry -> OutlinedButton({ store.cloudAgents.retry(computerId, status.cliId) }) {
                                Text("Retry")
                            }
                        }
                    }
                    if (status.tone == AgentStatusTone.BUSY && status.actions.any { it is AgentStatusAction.Reopen }) {
                        TextButton({ store.cloudAgents.cancelSignIn(computerId) }) { Text("Cancel") }
                    }
                }
            }
        }
    }
}

private fun formatElapsed(secs: ULong): String {
    val s = secs.toLong()
    return if (s < 60) "${s}s" else "${s / 60}m %02ds".format(s % 60)
}
