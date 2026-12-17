package ai.puppyone.mobile

import ai.puppyone.mobile.model.Store
import android.os.Handler
import android.os.Looper
import com.google.firebase.messaging.FirebaseMessaging
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage

/** The OS posts generic notification payloads in the background. Foreground
 * messages invalidate the directory, never executing an action from the wire. */
class MobilePush : FirebaseMessagingService() {
    companion object {
        fun register(store: Store) {
            FirebaseMessaging.getInstance().token.addOnSuccessListener { store.syncPush(it) }
        }
    }

    override fun onNewToken(token: String) {
        Handler(Looper.getMainLooper()).post { Store.get(applicationContext).syncPush(token) }
    }

    override fun onMessageReceived(message: RemoteMessage) {
        if (message.data["kind"] == "agent-update") {
            Handler(Looper.getMainLooper()).post { Store.get(applicationContext).reload() }
        }
    }
}
