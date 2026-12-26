package dev.oxideck.app

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import dev.oxideck.app.link.Pane
import dev.oxideck.app.link.PaneState
import dev.oxideck.app.link.Project
import dev.oxideck.app.link.Tab
import dev.oxideck.app.ui.OxiDeckTheme
import dev.oxideck.app.ui.ProjectList
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

class ProjectListTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun everyTerminalOfASplitTabCanBeOpened() {
        val opened = mutableListOf<Long>()
        val newTabs = mutableListOf<Long>()
        val split = Tab(9, "work", listOf(Pane(4, "Fix it", "claude", PaneState.Waiting), Pane(5, "logs")))
        compose.setContent {
            OxiDeckTheme {
                ProjectList(listOf(Project(1, "shop-app", "main", 0, listOf(split))), true, onOpen = { id, _ -> opened += id }) {
                    newTabs += it
                }
            }
        }

        compose.onNodeWithText("Needs you").assertIsDisplayed()
        compose.onNodeWithText("Fix it").performClick()
        compose.onNodeWithText("logs").performClick()
        compose.onNodeWithContentDescription("New tab").performClick()

        assertEquals(listOf(4L, 5L), opened)
        assertEquals(listOf(1L), newTabs)
    }
}
