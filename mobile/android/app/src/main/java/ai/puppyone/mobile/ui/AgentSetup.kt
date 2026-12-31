package ai.puppyone.mobile.ui

import ai.puppyone.mobile.model.Store
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import uniffi.po_mobile.AgentStatusTone
import uniffi.po_mobile.ComputerAgentsInfo

/** The CLI signs in on its cloud computer. Rust decides when the phone can recheck it. */
@Composable
fun AgentSetupCard(store: Store, info: ComputerAgentsInfo?, agent: String, modifier: Modifier = Modifier) {
    val status = info?.status?.takeIf { it.cliId == agent } ?: return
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
            if (status.canRetry) {
                OutlinedButton(onClick = { store.cloudAgents.retry(info.target, status.cliId) }) {
                    Text("Retry")
                }
            }
        }
    }
}

private fun formatElapsed(secs: ULong): String {
    val s = secs.toLong()
    return if (s < 60) "${s}s" else "${s / 60}m %02ds".format(s % 60)
}
