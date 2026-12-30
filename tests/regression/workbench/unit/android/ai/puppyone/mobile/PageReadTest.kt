package ai.puppyone.mobile

import ai.puppyone.mobile.model.PageRead
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withContext
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class PageReadTest {
    @Test fun multipleTapsOnlyLoadOnePageAndFailureKeepsLastGoodPage() = runTest {
        val calls = mutableListOf<Boolean>()
        val read = PageRead(this, { true }) { more ->
            calls += more
            if (calls.size == 2) error("temporary")
            if (more) listOf("one", "two") else listOf("one")
        }
        read.load(more = true)
        read.load()
        read.load()
        runCurrent()
        assertEquals(listOf(false), calls)
        assertEquals(listOf("one"), read.value)

        read.load(more = true)
        read.load(more = true)
        runCurrent()
        assertEquals(listOf(false, true), calls)
        assertEquals(listOf("one"), read.value)
        assertEquals("temporary", read.problem?.message)
        assertFalse(read.loading)

        read.load(more = true)
        runCurrent()
        assertEquals(listOf("one", "two"), read.value)
        assertNull(read.problem)
    }

    @Test fun cancelledBridgeCompletionCannotOverwriteNextVisit() = runTest {
        val first = CompletableDeferred<String>()
        val second = CompletableDeferred<String>()
        var calls = 0
        val read = PageRead(this, { true }) {
            val response = if (++calls == 1) first else second
            withContext(NonCancellable) { response.await() }
        }
        read.load()
        runCurrent()
        read.clear()
        read.load()
        runCurrent()
        first.complete("stale")
        runCurrent()
        assertTrue(read.loading)
        assertNull(read.value)
        second.complete("current")
        runCurrent()
        assertFalse(read.loading)
        assertEquals("current", read.value)
        read.clear()
        assertNull(read.value)
    }

    @Test fun revocationBlocksDispatchAndSuppressesLateResultsAndErrors() = runTest {
        for (fail in listOf(false, true)) {
            var admitted = true
            var calls = 0
            val response = CompletableDeferred<String>()
            val read = PageRead(this, { admitted }) {
                calls++
                response.await()
            }
            read.load()
            runCurrent()
            admitted = false
            if (fail) response.completeExceptionally(IllegalStateException("not visible"))
            else response.complete("previous")
            runCurrent()
            read.load()
            runCurrent()
            assertEquals(1, calls)
            assertNull(read.problem)
            assertNull(read.value)
            assertFalse(read.loading)
        }
    }
}
