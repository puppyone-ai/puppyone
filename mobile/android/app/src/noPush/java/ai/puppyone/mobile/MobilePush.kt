package ai.puppyone.mobile

import ai.puppyone.mobile.model.Store

/** Offline/development builds have no Firebase project. */
class MobilePush : android.app.Service() {
    override fun onBind(intent: android.content.Intent?) = null
    companion object {
        fun register(@Suppress("UNUSED_PARAMETER") store: Store) = Unit
    }
}
