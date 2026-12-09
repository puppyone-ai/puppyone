package ai.puppyone.mobile.model

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import java.text.DateFormat
import java.time.OffsetDateTime
import java.util.Date
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import uniffi.po_mobile.AgentsEvents
import uniffi.po_mobile.ChatEvents
import uniffi.po_mobile.Change
import uniffi.po_mobile.ComputerInfo
import uniffi.po_mobile.ComputerKind
import uniffi.po_mobile.Mobile
import uniffi.po_mobile.MobileEvents
import uniffi.po_mobile.SecureStore
import uniffi.po_mobile.SessionInfo
import uniffi.po_mobile.StepInfo
import uniffi.po_mobile.StepLane
import uniffi.po_mobile.TurnInfo
import uniffi.po_mobile.installSecureStore

// The shared Rust core (mobile/bridge, po-mobile): the same account, computers and Agent sessions as the desktop
// app, through the same backend. The views only draw what it hands the store.

object Core {
    /** The endpoints desktop ships (`desktop-cloud.json`, copied in by mobile/tools/build_bridge_android.sh). */
    fun start(ctx: Context, events: MobileEvents): Mobile? = runCatching {
        installSecureStore(KeystoreStore(ctx))
        val config = ctx.assets.open("desktop-cloud.json").bufferedReader().use { it.readText() }
        Mobile(config, ctx.filesDir.absolutePath, deviceProxy(ctx), events)
    }.getOrNull()

    /** The proxy Android uses now (Wi-Fi or global setting), as desktop follows the system proxy. */
    private fun deviceProxy(ctx: Context): String? {
        val info = ctx.getSystemService(ConnectivityManager::class.java)?.defaultProxy ?: return null
        val host = info.host?.takeIf { it.isNotEmpty() } ?: return null
        return if (info.port > 0) "http://$host:${info.port}" else null
    }
}

/** Hands the core's changes to the store on the main thread. */
class CoreEvents(private val apply: (Change) -> Unit) : MobileEvents {
    private val main = Handler(Looper.getMainLooper())
    override fun changed(change: Change) { main.post { apply(change) } }
}

class ChatListener(private val chatId: String, private val refresh: (String) -> Unit) : ChatEvents {
    private val main = Handler(Looper.getMainLooper())
    override fun changed() { main.post { refresh(chatId) } }
}

/** Receives Personal BYO CLI state changes, device codes, and browser sign-in URLs from core. */
class AgentsListener(
    private val ctx: Context,
    private val refresh: (String) -> Unit,
    private val onCode: (String, String) -> Unit,
) : AgentsEvents {
    private val main = Handler(Looper.getMainLooper())
    override fun changed(computerId: String) { main.post { refresh(computerId) } }
    override fun copyCode(computerId: String, code: String) {
        main.post {
            val cb = ctx.getSystemService(ClipboardManager::class.java)
            cb?.setPrimaryClip(ClipData.newPlainText("PuppyOne sign-in code", code))
            onCode(computerId, code)
        }
    }
    override fun openUrl(url: String) {
        main.post {
            runCatching {
                val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                ctx.startActivity(intent)
            }
        }
    }
}

/**
 * The sign-in, kept where only this app can read it: AES-GCM under a key in the Android Keystore, the sealed bytes
 * in the app's private preferences.
 */
class KeystoreStore(ctx: Context) : SecureStore {
    private val prefs = ctx.getSharedPreferences("core-secure", Context.MODE_PRIVATE)
    private val alias = "puppyone-core"

    private fun key(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getKey(alias, null) as? SecretKey)?.let { return it }
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        gen.init(KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build())
        return gen.generateKey()
    }

    override fun get(key: String): ByteArray? = runCatching {
        val sealed = Base64.decode(prefs.getString(key, null) ?: return null, Base64.NO_WRAP)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, sealed, 0, 12))
        cipher.doFinal(sealed, 12, sealed.size - 12)
    }.getOrNull()

    override fun set(key: String, value: ByteArray): Boolean = runCatching {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key())
        val sealed = cipher.iv + cipher.doFinal(value)
        prefs.edit().putString(key, Base64.encodeToString(sealed, Base64.NO_WRAP)).commit()
    }.getOrDefault(false)

    override fun delete(key: String): Boolean = prefs.edit().remove(key).commit()
}

fun Computer.Companion.of(v: ComputerInfo) = Computer(
    id = v.id, name = v.name, shape = v.shape, color = v.color, kind = if (v.kind == ComputerKind.CLOUD) "cloud" else "local",
    status = Status.ONLINE, size = null, region = null, hw = null, seen = null, folders = emptyList(),
    space = v.spaceName, updated = v.updatedMs,
)

fun Chat.Companion.of(v: SessionInfo): Chat {
    val updated = parseTime(v.updatedAt)
    return Chat(
        id = v.id, c = v.computerId, f = null, a = agentKey(v.agentId), model = null, t = v.title,
        tm = updated?.let(::compactTime) ?: "", st = ChatState.DONE, turns = emptyList(),
        updated = updated, owner = v.ownerName, shared = v.shared,
    )
}

/** The Agent a session runs (`cloud_pi` sessions run the built-in PuppyOne Agent). */
fun agentKey(agentId: String): String = agentId.lowercase().let {
    when {
        "claude" in it -> "claude"
        "codex" in it -> "codex"
        "copilot" in it -> "copilot"
        else -> "puppy"
    }
}

fun parseTime(s: String): Long? = runCatching { OffsetDateTime.parse(s).toInstant().toEpochMilli() }.getOrNull()

/** As the desktop sidebar says it: "Now", "5m ago", "4h ago", "Yesterday", "3d ago", then a date. */
fun compactTime(ms: Long): String {
    val secs = ((System.currentTimeMillis() - ms) / 1000).coerceAtLeast(0)
    return when {
        secs < 60 -> "Now"
        secs < 3600 -> "${secs / 60}m ago"
        secs < 86_400 -> "${secs / 3600}h ago"
        secs < 172_800 -> "Yesterday"
        secs < 604_800 -> "${secs / 86_400}d ago"
        else -> DateFormat.getDateInstance(DateFormat.MEDIUM).format(Date(ms))
    }
}

fun Turn.Companion.of(t: TurnInfo) = Turn(
    u = t.prompt,
    worked = if (t.running) null else t.durationMs?.let { Math.round(it / 100) / 10.0 },
    live = if (t.running) "working" else null,
    steps = t.steps.map { Step.of(it) },
    a = MarkdownBlocks.parse(t.answer),
    startedAt = if (t.running) t.startedAtMs?.toLong() ?: System.currentTimeMillis() else null,
    id = t.id,
)

fun Step.Companion.of(s: StepInfo): Step {
    val kind = when (s.kind) {
        StepLane.THINK, StepLane.WAIT -> StepKind.THINK
        StepLane.EXPLORE -> StepKind.EXPLORE
        StepLane.RUN -> StepKind.RUN
        StepLane.EDIT -> StepKind.EDIT
    }
    val think = s.kind == StepLane.THINK
    return Step(
        k = kind, v = if (think) "Thought" else s.label,
        o = if (think) s.summary.lineSequence().firstOrNull().orEmpty() else s.summary,
        m = if (s.failed) "Failed" else s.durationMs?.let { fmtSeconds(Math.round(it / 100) / 10.0) },
        out = s.output.ifEmpty { if (think && s.summary.isNotEmpty()) s.summary else null },
        failed = s.failed, live = s.running, id = s.id,
    )
}

/** The answer's Markdown as the blocks the chat draws (paragraphs, headings, list items, code). */
object MarkdownBlocks {
    fun parse(md: String): List<Block> {
        val blocks = mutableListOf<Block>()
        val para = mutableListOf<String>()
        var code: MutableList<String>? = null
        fun flush() {
            val text = para.joinToString("\n").trim()
            if (text.isNotEmpty()) blocks += Block("p", text)
            para.clear()
        }
        for (raw in md.split("\n")) {
            val line = raw.trim()
            if (line.startsWith("```")) {
                val c = code
                if (c != null) { blocks += Block("code", c.joinToString("\n")); code = null } else { flush(); code = mutableListOf() }
                continue
            }
            code?.let { it += raw; continue }
            when {
                line.isEmpty() -> flush()
                line.startsWith("#") -> { flush(); blocks += Block("h", line.trimStart('#').trim()) }
                line.startsWith("- ") || line.startsWith("* ") -> { flush(); blocks += Block("li", line.drop(2)) }
                Regex("^\\d+\\. ").containsMatchIn(line) -> { flush(); blocks += Block("li", line.substringAfter(". ")) }
                line.startsWith("> ") -> { flush(); blocks += Block("note", line.drop(2)) }
                else -> para += line
            }
        }
        code?.let { blocks += Block("code", it.joinToString("\n")) }
        flush()
        return blocks
    }
}
