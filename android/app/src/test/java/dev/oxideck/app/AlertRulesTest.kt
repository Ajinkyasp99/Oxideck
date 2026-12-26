package dev.oxideck.app

import dev.oxideck.app.alerts.Alert
import dev.oxideck.app.alerts.AlertRules
import dev.oxideck.app.link.Agent
import dev.oxideck.app.link.Approval
import dev.oxideck.app.link.Task
import dev.oxideck.app.link.TaskState
import org.junit.Assert.assertEquals
import org.junit.Test

class AlertRulesTest {
    private val rules = AlertRules()

    private fun task(state: TaskState, updated: Long = 1, vararg approvals: String) = Task(
        id = "a",
        agent = Agent.Claude,
        folder = "/work",
        title = "Fix it",
        state = state,
        detail = "",
        updated = updated,
        approvals = approvals.map { Approval(it, "Bash", "ls", "/work") },
    )

    @Test
    fun aTaskAlertsWhenItWaitsAndWhenItIsDone() {
        assertEquals(emptyList<Alert>(), rules.update(listOf(task(TaskState.Running))))

        val waiting = task(TaskState.Waiting, 2, "one")
        assertEquals(listOf(Alert.Show(waiting)), rules.update(listOf(waiting)))
        assertEquals(listOf(Alert.Clear("a")), rules.update(listOf(task(TaskState.Running, 3))))

        val done = task(TaskState.Done, 4)
        assertEquals(listOf(Alert.Show(done)), rules.update(listOf(done)))
    }

    @Test
    fun theSameThingAlertsOnlyOnce() {
        rules.update(listOf(task(TaskState.Waiting, 1, "one")))
        assertEquals(emptyList<Alert>(), rules.update(listOf(task(TaskState.Waiting, 2, "one"))))

        val another = task(TaskState.Waiting, 3, "one", "two")
        assertEquals(listOf(Alert.Show(another)), rules.update(listOf(another)))
    }

    @Test
    fun onlyWaitingTasksAlertWhenTheAppStarts() {
        assertEquals(emptyList<Alert>(), rules.update(listOf(task(TaskState.Done), task(TaskState.Failed))))

        val waiting = task(TaskState.Waiting)
        assertEquals(listOf(Alert.Show(waiting)), AlertRules().update(listOf(waiting)))
    }

    @Test
    fun aTaskStoppedByTheUserOnlyClearsItsAlert() {
        rules.update(listOf(task(TaskState.Waiting, 1, "one")))

        assertEquals(listOf(Alert.Clear("a")), rules.update(listOf(task(TaskState.Stopped, 2))))
        assertEquals(listOf(Alert.Clear("a")), rules.update(emptyList()))
    }
}
