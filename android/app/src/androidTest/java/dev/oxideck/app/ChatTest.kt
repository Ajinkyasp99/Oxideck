package dev.oxideck.app

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Surface
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import dev.oxideck.app.ui.ChatView
import dev.oxideck.app.ui.OxiDeckTheme
import dev.oxideck.app.ui.readConversation
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

class ChatTest {
    @get:Rule
    val compose = createComposeRule()

    private val rule = "─".repeat(60)

    private fun show(text: String, connected: Boolean = true, onPick: (Int) -> Unit = {}) = compose.setContent {
        OxiDeckTheme { Surface { ChatView(readConversation(text), null, connected, Modifier.fillMaxSize(), onPick = onPick) } }
    }

    @Test
    fun commandsAreFoldedUntilTheyAreTapped() {
        show("❯ go\n\n● Bash(cargo test)\n  ⎿  3 passed\n\n● All good.\n\n$rule\n❯ \n$rule\n  ? for shortcuts")

        compose.onNodeWithText("All good.").assertIsDisplayed()
        compose.onNodeWithText("3 passed").assertDoesNotExist()
        compose.onNodeWithText("Bash(cargo test)").performClick()
        compose.onNodeWithText("3 passed").assertIsDisplayed()
    }

    @Test
    fun aLongConversationStartsAtItsEnd() {
        show((1..60).joinToString("\n\n") { "● Message $it" } + "\n\n$rule\n❯ \n$rule\n  ? for shortcuts")

        compose.onNodeWithText("Message 60").assertIsDisplayed()
    }

    @Test
    fun anOptionCanBePicked() {
        val picked = mutableListOf<Int>()
        show("❯ go\n\n$rule\n Proceed?\n ❯ 1. Yes\n   2. No\n", onPick = { picked += it })

        compose.onNodeWithText("No").performClick()

        assertEquals(listOf(1), picked)
    }

    @Test
    fun nothingCanBePickedWithoutTheLaptop() {
        show("❯ go\n\n$rule\n Proceed?\n ❯ 1. Yes\n   2. No\n", connected = false)

        compose.onNodeWithText("Yes").assertIsNotEnabled()
    }
}
