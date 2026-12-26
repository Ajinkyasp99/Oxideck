package dev.oxideck.app

import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeUp
import dev.oxideck.app.link.Approval
import dev.oxideck.app.ui.ApprovalView
import org.junit.Rule
import org.junit.Test

class ApprovalTest {
    @get:Rule
    val compose = createComposeRule()

    private fun show(request: String) =
        compose.setContent { ApprovalView(Approval("1", "Bash", request, "/work"), connected = true) }

    @Test
    fun aShortRequestCanBeAllowedRightAway() {
        show("ls")

        compose.onNodeWithText("Allow").assertIsEnabled()
    }

    @Test
    fun aLongRequestCanOnlyBeAllowedAfterReadingToTheEnd() {
        show("ls\n".repeat(60) + "rm important")

        compose.onNodeWithText("Allow").assertIsNotEnabled()
        compose.onNodeWithText("Deny").assertIsEnabled()
        repeat(12) { compose.onNodeWithTag("request").performTouchInput { swipeUp() } }
        compose.onNodeWithText("Allow").assertIsEnabled()
    }
}
