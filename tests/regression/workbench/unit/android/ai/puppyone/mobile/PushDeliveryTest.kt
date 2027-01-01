package ai.puppyone.mobile

import ai.puppyone.mobile.model.PushDelivery
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.*
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class PushDeliveryTest {
    @Test fun aTokenArrivingBeforeLoginIsRememberedAndAnInFlightIntentIsNotRepeated() = runTest {
        val requests = mutableListOf<String>()
        val result = CompletableDeferred<Boolean>()
        var changed = 0
        val delivery = PushDelivery(this, { token, _, _ -> requests += token; result.await() }) { changed++ }
        delivery.sync("A", false, true, true)
        runCurrent()
        assertTrue(requests.isEmpty())
        delivery.sync(null, true, true, true)
        runCurrent()
        delivery.sync("A", true, true, true)
        runCurrent()
        assertEquals(listOf("A"), requests)
        assertFalse(delivery.ready)
        result.complete(true)
        runCurrent()
        assertTrue(delivery.ready)
        assertEquals(1, changed)
    }

    @Test fun aLateRegistrationCannotOverrideDeniedPermissions() = runTest {
        val result = CompletableDeferred<Boolean>()
        var changes = 0
        val delivery = PushDelivery(this, { _, approvals, _ -> if (approvals) result.await() else true }) { changes++ }
        delivery.sync("A", true, true, true)
        runCurrent()
        delivery.sync(null, true, false, false)
        runCurrent()
        result.complete(true)
        runCurrent()
        assertFalse(delivery.ready)
        assertEquals(1, changes)
    }

    @Test fun switchingAccountsFencesBothTheWithdrawalAndOldCompletions() = runTest {
        val old = CompletableDeferred<Boolean>()
        val withdrawal = CompletableDeferred<Boolean>()
        var exits = 0
        var calls = 0
        val delivery = PushDelivery(this, { token, approvals, _ ->
            calls++
            when {
                !approvals -> withdrawal.await()
                token == "old" -> old.await()
                else -> true
            }
        }) {}
        delivery.sync("old", true, true, true)
        runCurrent()
        delivery.signOut { exits++ }
        delivery.signOut { exits++ }
        delivery.sync("new", true, true, false)
        runCurrent()
        assertEquals(2, calls)
        assertFalse(delivery.ready)
        delivery.reset()
        delivery.sync(null, true, true, false)
        runCurrent()
        old.complete(false)
        withdrawal.complete(true)
        runCurrent()
        assertEquals(0, exits)
        assertEquals(3, calls)
        assertTrue(delivery.ready)
        assertFalse(delivery.signingOut)
    }

    @Test fun signOutIsImmediateWithoutATokenAndStillCompletesOnNetworkFailure() = runTest {
        var exits = 0
        val delivery = PushDelivery(this, { _, _, _ -> error("offline") }) {}
        delivery.signOut { exits++ }
        delivery.signOut { exits++ }
        assertEquals(1, exits)
        delivery.reset()
        delivery.sync("A", true, true, false)
        runCurrent()
        assertFalse(delivery.ready)
        delivery.signOut { exits++ }
        runCurrent()
        assertEquals(2, exits)
    }
}
