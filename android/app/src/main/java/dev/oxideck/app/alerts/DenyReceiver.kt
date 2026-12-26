package dev.oxideck.app.alerts

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import dev.oxideck.app.app
import dev.oxideck.app.link.LinkState
import dev.oxideck.app.link.ToHub
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import java.io.IOException

/** Deny in a notification. */
class DenyReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val task = intent.getStringExtra(TASK) ?: return
        val approval = intent.getStringExtra(APPROVAL) ?: return
        val laptop = context.app.laptop
        val pending = goAsync()
        context.app.scope.launch {
            try {
                withTimeoutOrNull(CONNECT_MS) { laptop.state.first { it is LinkState.Connected } }
                laptop.ask(ToHub.Decide(approval, allow = false))
            } catch (error: IOException) {
                Notifications.notSent(context, task, error.message.orEmpty())
            } finally {
                pending.finish()
            }
        }
    }

    companion object {
        const val TASK = "task"
        const val APPROVAL = "approval"
        private const val CONNECT_MS = 5_000L
    }
}
