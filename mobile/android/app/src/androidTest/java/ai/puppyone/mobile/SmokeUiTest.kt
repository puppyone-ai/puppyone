package ai.puppyone.mobile

import android.Manifest
import android.content.Intent
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.core.app.ActivityScenario
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.rule.GrantPermissionRule
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * End-to-end Compose UI smoke test on the sample backend (mirroring iOS 8.1):
 * launch -> computers & chats home -> open a computer -> return to chat list -> open a chat ->
 * send a message -> verify both the sent prompt and the sample backend's reply appear.
 */
@RunWith(AndroidJUnit4::class)
class SmokeUiTest {
    @get:Rule
    val notificationPermissionRule: GrantPermissionRule =
        GrantPermissionRule.grant(Manifest.permission.POST_NOTIFICATIONS)

    @get:Rule
    val composeRule = createEmptyComposeRule()

    @Test
    fun launchOpenComputerOpenChatAndSendMessage() {
        val intent = Intent(
            ApplicationProvider.getApplicationContext(),
            MainActivity::class.java,
        ).putExtra("sample", true)

        // BusyLight, CameraScreen (withFrameMillis), and Spinner animate continuously in sample mode;
        // drive frames explicitly so ComposeIdlingResource never blocks on infinite animations.
        composeRule.mainClock.autoAdvance = false

        ActivityScenario.launch<MainActivity>(intent).use { scenario ->
            waitFor(hasText("To-Do-List"), timeoutMillis = 10_000)
            composeRule.onNodeWithText("To-Do-List").assertIsDisplayed()
            composeRule.onNodeWithText("ThinkPad").assertIsDisplayed()

            // 1. Tap a computer to open ComputerScreen and confirm its tabs render.
            composeRule.onNodeWithText("To-Do-List").performClick()
            waitFor(hasText("Files"), timeoutMillis = 5_000)
            waitFor(hasText("Screen"), timeoutMillis = 5_000)
            composeRule.mainClock.advanceTimeBy(500)
            composeRule.onNodeWithText("Files").assertIsDisplayed()
            composeRule.onNodeWithText("Screen").assertIsDisplayed()

            // Navigate back to Home via the Android back dispatcher (exercises BackHandler -> store.pop()).
            scenario.onActivity { it.onBackPressedDispatcher.onBackPressed() }
            waitFor(hasText("Git 文件清单验收"), timeoutMillis = 5_000)
            composeRule.mainClock.advanceTimeBy(500)

            // 2. Open an idle chat from To-Do-List's chat list.
            composeRule.onNodeWithText("Git 文件清单验收").performClick()
            waitFor(hasSetTextAction(), timeoutMillis = 5_000)
            // Let AnimatedContent exit Home so only ChatScreen's buttons remain in the semantics tree.
            composeRule.mainClock.advanceTimeBy(500)

            // 3. Composer send button starts disabled, enables once text is entered, and sends the turn.
            val buttonsMatcher = SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button)
            composeRule.onAllNodes(buttonsMatcher).onLast().assertIsNotEnabled()

            val prompt = "Smoke hello from Android"
            composeRule.onNode(hasSetTextAction()).performTextInput(prompt)
            composeRule.mainClock.advanceTimeByFrame()

            val sendButton = composeRule.onAllNodes(buttonsMatcher).onLast()
            sendButton.assertIsEnabled()
            sendButton.performClick()

            // 4. Sent message and simulated sample reply both appear in the conversation.
            waitFor(hasText(prompt, substring = true), timeoutMillis = 10_000)
            waitFor(hasText("收到：「$prompt」", substring = true), timeoutMillis = 15_000)
            composeRule.onNodeWithText("收到：「$prompt」", substring = true).assertIsDisplayed()
        }
    }

    private fun waitFor(matcher: SemanticsMatcher, timeoutMillis: Long) {
        val deadline = System.currentTimeMillis() + timeoutMillis
        while (System.currentTimeMillis() < deadline) {
            composeRule.mainClock.advanceTimeBy(100)
            val nodes = composeRule
                .onAllNodes(matcher)
                .fetchSemanticsNodes(atLeastOneRootRequired = false)
            if (nodes.isNotEmpty()) {
                return
            }
            Thread.sleep(50)
        }
        error("Timed out after ${timeoutMillis}ms waiting for matcher: ${matcher.description}")
    }
}
