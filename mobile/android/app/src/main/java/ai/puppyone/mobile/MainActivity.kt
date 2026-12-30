package ai.puppyone.mobile

import ai.puppyone.mobile.model.Route
import ai.puppyone.mobile.model.Store
import ai.puppyone.mobile.ui.App
import ai.puppyone.mobile.ui.PuppyTheme
import android.Manifest
import android.content.pm.ApplicationInfo
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.browser.customtabs.CustomTabsIntent
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import android.net.Uri

class MainActivity : ComponentActivity() {
    private val isDebuggable by lazy { (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE) != 0 }
    private val byoDemoMode by lazy {
        if (isDebuggable) intent?.getStringExtra("byo_demo")?.trim()?.takeIf { it.isNotEmpty() } else null
    }
    private val store by lazy {
        val demo = byoDemoMode
        when {
            demo != null -> Store.byoDemo(this, demo)
            isDebuggable && intent?.getBooleanExtra("sample", false) == true -> Store.sample(this)
            else -> Store.get(this)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        Notifications.channels(this)
        openFrom(intent)
        setContent {
            val demo = byoDemoMode
            if (isDebuggable && intent?.getBooleanExtra("markdown_sample", false) == true) {
                PuppyTheme(store.appearance) { ai.puppyone.mobile.ui.MarkdownSampleScreen() }
            } else if (demo != null) {
                PuppyTheme(store.appearance) {
                    ai.puppyone.mobile.ui.NewChatScreen(
                        store = store,
                        r = Route.NewChatR(cid = "demo-studio"),
                        initialAgentMenuOpen = demo == "menu",
                    )
                }
            } else {
                PuppyTheme(store.appearance) { App(store) }
            }
            // Asked once the account's computers are on screen: never over the sign-in, nor while a saved
            // sign-in is still being checked (it may turn out expired).
            val ask = store.askForNotifications
            LaunchedEffect(ask) { if (ask) requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1) }
            // The sign-in page opens in a Custom Tab; once the core has its answer the app comes back to the front.
            val url = store.signInUrl
            var shown by remember { mutableStateOf<String?>(null) }
            LaunchedEffect(url) {
                if (url != null && url != shown) {
                    shown = url
                    CustomTabsIntent.Builder().build().launchUrl(this@MainActivity, Uri.parse(url))
                } else if (url == null && shown != null) {
                    shown = null
                    startActivity(Intent(this@MainActivity, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP))
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        openFrom(intent)
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        store.sync()
        if (store.capabilities.push) MobilePush.register(store)
    }

    override fun onStart() {
        super.onStart()
        store.foreground = true
        store.sync()
        store.reload()
        if (store.capabilities.push) MobilePush.register(store)
    }
    override fun onStop() { super.onStop(); store.screens.releaseInput(); store.foreground = false }

    private fun openFrom(intent: Intent?) {
        if (isDebuggable && intent?.getBooleanExtra("new_chat", false) == true) {
            intent.removeExtra("new_chat")
            store.push(Route.NewChatR())
            return
        }
        if (intent?.getStringExtra("kind") == "agent-update") {
            store.reload()
            return
        }
        val id = intent?.getStringExtra("chat") ?: return
        intent.removeExtra("chat")
        if (store.chat(id) == null) return
        store.stack.clear()
        store.push(Route.ChatR(id))
    }
}
