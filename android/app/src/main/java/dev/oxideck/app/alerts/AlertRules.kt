package dev.oxideck.app.alerts

import dev.oxideck.app.link.Task
import dev.oxideck.app.link.TaskState

sealed interface Alert {
    /** Tell the user about this task. Replaces what was said about it before. */
    data class Show(val task: Task) : Alert

    /** Nothing to tell any more. */
    data class Clear(val taskId: String) : Alert
}

/** Decides what is worth an alert, from one task list to the next. */
class AlertRules {
    private var known = emptyMap<String, Task>()

    fun update(tasks: List<Task>): List<Alert> {
        val old = known
        known = tasks.associateBy { it.id }
        val gone = (old.keys - known.keys).map { Alert.Clear(it) }
        return gone + tasks.mapNotNull { task -> decide(old[task.id], task) }
    }

    private fun decide(old: Task?, task: Task): Alert? = when (task.state) {
        TaskState.Running, TaskState.Stopped ->
            if (old != null && old.state != task.state) Alert.Clear(task.id) else null
        TaskState.Waiting -> {
            val same = old?.state == TaskState.Waiting &&
                old.detail == task.detail && old.approvals == task.approvals
            if (same) null else Alert.Show(task)
        }
        // A task that was already over when this app first heard of it is old news.
        TaskState.Done, TaskState.Failed ->
            if (old != null && (old.state != task.state || old.updated != task.updated)) Alert.Show(task) else null
    }
}
