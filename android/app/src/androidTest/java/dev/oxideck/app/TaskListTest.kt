package dev.oxideck.app

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import dev.oxideck.app.link.Agent
import dev.oxideck.app.link.Task
import dev.oxideck.app.link.TaskState
import dev.oxideck.app.ui.AgentList
import dev.oxideck.app.ui.OxiDeckTheme
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

class TaskListTest {
    @get:Rule
    val compose = createComposeRule()

    private var tasks by mutableStateOf(emptyList<Task>())
    private val opened = mutableListOf<Long>()

    private fun task(name: String, state: TaskState, detail: String = "", pane: Long? = 1) =
        Task(name, Agent.Claude, "/work/app", name, state, detail, System.currentTimeMillis() / 1000, pane = pane)

    private fun show(vararg shown: Task) {
        tasks = shown.toList()
        compose.setContent {
            OxiDeckTheme {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    AgentList(tasks, emptyList(), connected = true, onOpenSession = {}, onOpenPane = { id, _ -> opened += id })
                }
            }
        }
    }

    @Test
    fun aLongAnswerCanBeRepliedToWithoutScrolling() {
        show(task("Long one", TaskState.Done, "A line of the answer.\n\n".repeat(80), pane = 7))

        compose.onNodeWithText("Long one").performClick()

        compose.onNodeWithTag("answer").assertIsDisplayed()
        compose.onNodeWithText("Open and reply").assertIsDisplayed().performClick()
        assertEquals(listOf(7L), opened)
        compose.onNodeWithTag("answer").assertDoesNotExist()
    }

    @Test
    fun theOpenAnswerStaysWithItsTaskWhenTheOrderChanges() {
        val first = task("First", TaskState.Done, "Answer one")
        val second = task("Second", TaskState.Done, "Answer two")
        show(first, second)
        compose.onNodeWithText("First").performClick()

        tasks = listOf(second, first)

        compose.onNodeWithText("Answer one").assertIsDisplayed()
        compose.onNodeWithText("Answer two").assertDoesNotExist()
    }

    @Test
    fun tabsShowOnlyTheirTasks() {
        show(task("Busy", TaskState.Running), task("Asks", TaskState.Waiting), task("Ready", TaskState.Done))

        compose.onNodeWithText("Active 2").performClick()
        compose.onNodeWithText("Busy").assertIsDisplayed()
        compose.onNodeWithText("Asks").assertIsDisplayed()
        compose.onNodeWithText("Ready").assertDoesNotExist()

        compose.onNodeWithText("Finished 1").performClick()
        compose.onNodeWithText("Ready").assertIsDisplayed()
        assertEquals(0, compose.onAllNodesWithText("Busy").fetchSemanticsNodes().size)
    }

    @Test
    fun aTaskOutsideATerminalSaysWhereToAnswer() {
        show(task("Elsewhere", TaskState.Done, "Answer", pane = null))

        compose.onNodeWithText("Elsewhere").performClick()

        compose.onNodeWithText("Open and reply").assertDoesNotExist()
        compose.onNodeWithText("It runs outside OxiShell, so reply on the laptop.").assertIsDisplayed()
    }
}
