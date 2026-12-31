package ai.puppyone.mobile.screen

import ai.puppyone.mobile.model.Computer
import uniffi.po_mobile.Mobile
import uniffi.po_mobile.ScreenControl

/** Each computer has one stream. A retired feed can neither open nor release
 * the control of a newly admitted computer with the same display ID. */
internal class WorkspaceScreens(
    private val computer: (String) -> Computer?,
    private val service: () -> Mobile?,
    private val preview: Boolean,
) {
    private val feeds = mutableMapOf<String, ScreenFeed>()
    private val previews = mutableMapOf<String, ScreenInput>()

    fun feed(id: String): ScreenFeed = feeds.getOrPut(id) {
        val target = computer(id)?.target
        ScreenFeed { events, output ->
            if (target == null || computer(id)?.target != target) null
            else service()?.openScreen(target, true, events, output)
        }
    }

    fun input(id: String): ScreenInput {
        if (!preview) return feed(id).input
        return previews.getOrPut(id) {
            ScreenInput(ScreenControl.AVAILABLE) { enabled ->
                if (enabled && computer(id)?.status?.isUp == true) ScreenControl.ENABLED
                else ScreenControl.AVAILABLE
            }
        }
    }

    fun revoke(id: String) {
        feeds.remove(id)?.revoke()
        previews.remove(id)?.observe(ScreenControl.UNAVAILABLE)
    }

    fun releaseInput() {
        feeds.values.forEach { it.input.release() }
        previews.values.forEach { it.release() }
    }

    fun clear() {
        feeds.values.forEach { it.revoke() }
        feeds.clear()
        previews.values.forEach { it.observe(ScreenControl.UNAVAILABLE) }
        previews.clear()
    }
}
