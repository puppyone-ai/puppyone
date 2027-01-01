package ai.puppyone.mobile

import ai.puppyone.mobile.screen.ScreenInput
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.po_mobile.ScreenControl

class ScreenInputTest {
    @Test fun takeoverRequiresAcknowledgementAndReleaseIsIdempotent() {
        val requests = mutableListOf<Boolean>()
        var accepted = false
        val input = ScreenInput { enabled ->
            requests += enabled
            if (enabled && accepted) ScreenControl.ENABLED else ScreenControl.AVAILABLE
        }
        input.toggle()
        assertTrue(requests.isEmpty())
        input.observe(ScreenControl.AVAILABLE)
        input.toggle()
        assertFalse(input.enabled)
        accepted = true
        input.toggle()
        assertTrue(input.enabled)
        input.release()
        input.release()
        assertFalse(input.enabled)
        assertEquals(listOf(true, true, false), requests)
    }

    @Test fun missingTheOpeningEventNeverKeepsInputOnTheNextConnection() {
        var calls = 0
        val input = ScreenInput(ScreenControl.AVAILABLE) { calls++; ScreenControl.ENABLED }
        input.toggle()
        assertTrue(input.enabled)
        input.observe(ScreenControl.AVAILABLE)
        assertFalse(input.enabled)
        assertTrue(input.available)
        input.observe(ScreenControl.UNAVAILABLE)
        input.toggle()
        assertFalse(input.available)
        assertEquals(1, calls)
    }
}
