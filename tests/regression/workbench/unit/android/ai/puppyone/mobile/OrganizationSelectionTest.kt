package ai.puppyone.mobile

import ai.puppyone.mobile.model.ComputerCreation
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.fail
import org.junit.Test

class OrganizationSelectionTest {
    @Test fun losingTheDestinationKeepsTheChoiceAndDoesNotAttemptCreation() = runBlocking {
        val form = ComputerCreation()
        form.select("b")
        form.directoryChanged(available = false, current = emptySet())
        form.submit(
            prepare = { error("a revoked choice cannot be prepared") },
            current = { false },
            create = { error("a revoked choice cannot be submitted") },
            created = { fail("a revoked choice cannot navigate") },
        )
        assertEquals("b", form.selected)
        assertFalse(form.busy)
    }
}
