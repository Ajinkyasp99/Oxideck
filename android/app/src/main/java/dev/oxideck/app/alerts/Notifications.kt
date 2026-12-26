package dev.oxideck.app.alerts

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.graphics.drawable.Icon
import dev.oxideck.app.MainActivity
import dev.oxideck.app.R
import dev.oxideck.app.link.LinkState
import dev.oxideck.app.link.Task
import dev.oxideck.app.link.TaskState

/** Everything OxiDeck shows in the notification shade. */
object Notifications {
    const val CONNECTION_ID = 1
    private const val CONNECTION = "connection"
    private const val NEEDS_YOU = "needs_you"
    private const val FINISHED = "finished"
    private const val TASK_TAG = "task"

    fun createChannels(context: Context) = context.notifications.createNotificationChannels(
        listOf(
            NotificationChannel(NEEDS_YOU, "An agent needs you", NotificationManager.IMPORTANCE_HIGH),
            NotificationChannel(FINISHED, "An agent is done", NotificationManager.IMPORTANCE_DEFAULT),
            NotificationChannel(CONNECTION, "Connection", NotificationManager.IMPORTANCE_LOW).apply {
                description = "Shown while OxiDeck listens for your laptop."
                setShowBadge(false)
            },
        ),
    )

    fun connection(context: Context, state: LinkState, laptop: String): Notification {
        val text = when (state) {
            is LinkState.Connected -> "Connected to $laptop"
            LinkState.NoWifi -> "Waiting for Wi-Fi"
            else -> "Looking for $laptop"
        }
        return builder(context, CONNECTION).setContentTitle(text).setOngoing(true).build()
    }

    fun apply(context: Context, alert: Alert) = when (alert) {
        is Alert.Clear -> context.notifications.cancel(TASK_TAG, alert.taskId.hashCode())
        is Alert.Show -> show(context, alert.task)
    }

    /** Replaces a task's notification when its answer didn't get through. */
    fun notSent(context: Context, taskId: String, reason: String) {
        val notification = builder(context, NEEDS_YOU).setContentTitle("Your answer was not sent")
            .setContentText(reason).setAutoCancel(true).build()
        context.notifications.notify(TASK_TAG, taskId.hashCode(), notification)
    }

    private fun show(context: Context, task: Task) {
        val (channel, title) = when (task.state) {
            TaskState.Waiting -> NEEDS_YOU to "${task.agent.label} needs you"
            TaskState.Failed -> FINISHED to "${task.agent.label} stopped with an error"
            else -> FINISHED to "${task.agent.label} is done"
        }
        val approval = task.approvals.firstOrNull()
        val text = approval?.let { "${it.tool}: ${it.request}" } ?: task.detail.ifEmpty { task.title }
        val hidden = builder(context, channel).setContentTitle(title).build()
        val notification = builder(context, channel)
            .setContentTitle(title)
            .setContentText(text)
            .setSubText(task.folder.substringAfterLast('/'))
            .setStyle(Notification.BigTextStyle().bigText(text))
            .setAutoCancel(true)
            // Commands and answers stay hidden on the lock screen.
            .setVisibility(Notification.VISIBILITY_PRIVATE)
            .setPublicVersion(hidden)
        // No Allow here, because Android cuts long commands off. The app shows all of it first.
        if (approval != null) {
            if (task.approvals.size == 1) notification.addAction(deny(context, task.id, approval.id))
            notification.addAction(action(context, "Review", openApp(context)))
        }
        context.notifications.notify(TASK_TAG, task.id.hashCode(), notification.build())
    }

    private fun deny(context: Context, task: String, approval: String): Notification.Action {
        val intent = Intent(context, DenyReceiver::class.java)
            .putExtra(DenyReceiver.TASK, task)
            .putExtra(DenyReceiver.APPROVAL, approval)
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        return action(context, "Deny", PendingIntent.getBroadcast(context, approval.hashCode(), intent, flags))
    }

    private fun action(context: Context, label: String, intent: PendingIntent) =
        Notification.Action.Builder(Icon.createWithResource(context, R.drawable.ic_notify), label, intent).build()

    private fun openApp(context: Context) = PendingIntent.getActivity(
        context,
        0,
        Intent(context, MainActivity::class.java).setAction(MainActivity.SHOW_TASKS),
        PendingIntent.FLAG_IMMUTABLE,
    )

    private fun builder(context: Context, channel: String) = Notification.Builder(context, channel)
        .setSmallIcon(R.drawable.ic_notify)
        .setColor(context.getColor(R.color.accent))
        .setContentIntent(openApp(context))

    private val Context.notifications get() = getSystemService(NotificationManager::class.java)
}
