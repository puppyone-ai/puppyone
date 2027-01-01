package ai.puppyone.mobile

import ai.puppyone.mobile.model.ComputerCreation
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test
import uniffi.po_mobile.CreationIntent
import uniffi.po_mobile.CreationProblem
import uniffi.po_mobile.MobileException

class ComputerCreationTest {
    private val first = CreationIntent("org", "Lab", "imacg3", "#5D7D9C", "key")

    @Test fun quotaIsTypedAndChangingOrganizationsClearsIt() = runBlocking {
        val form = ComputerCreation()
        form.directoryChanged(true, setOf("one"))
        form.submit({ first }, { true }, {
            throw MobileException.Creation(CreationProblem.PERMISSION_DENIED,
                "Your plan has no room for another cloud computer.")
        }, { fail() })
        assertFalse(form.full)
        form.submit({ first }, { true }, {
            throw MobileException.Creation(CreationProblem.PROJECT_LIMIT_REACHED, "已达到云电脑数量上限。")
        }, { fail() })
        assertTrue(form.full)
        assertEquals("已达到云电脑数量上限。", form.error)
        form.directoryChanged(true, setOf("one", "two"))
        assertTrue(form.full)
        form.directoryChanged(true, setOf("two"))
        assertFalse(form.full)
        form.select("other")
        assertNull(form.error)
        form.submit({ old ->
            assertNull(old)
            first.copy(organizationId = "other")
        }, { true }, { "other-computer" }, { assertEquals("other-computer", it) })
    }

    @Test fun manualRetryReusesTheAttemptButRefreshDoesNotSubmit() = runBlocking {
        val form = ComputerCreation()
        var calls = 0
        form.submit({ first }, { true }, {
            calls++
            throw MobileException.Creation(CreationProblem.OUTCOME_UNKNOWN, "Check the directory")
        }, { fail() })
        form.directoryChanged(true, setOf("existing"))
        assertEquals(1, calls)
        form.submit({ previous -> requireNotNull(previous) }, { true }, {
            calls++
            assertEquals(first, it)
            "new"
        }, { assertEquals("new", it) })
        assertEquals(2, calls)
        assertNull(form.error)
    }

    @Test fun lateResultsAndDuplicateTapsCannotPublish() = runBlocking {
        for (failure in listOf(true, false)) {
            var current = true
            val form = ComputerCreation()
            val release = CompletableDeferred<Unit>()
            val task = launch(start = CoroutineStart.UNDISPATCHED) {
                form.submit({ first }, { current }, {
                    release.await()
                    if (failure) throw MobileException.Creation(CreationProblem.PROJECT_LIMIT_REACHED, "Old")
                    "stale"
                }, { fail("Reopened a retired form") })
            }
            assertTrue(form.busy)
            form.submit({ first }, { true }, { error("double tap") }, { fail() })
            assertTrue(form.busy)
            current = false
            release.complete(Unit)
            task.join()
            assertFalse(form.busy)
            assertFalse(form.full)
            assertNull(form.error)
        }
    }
}
