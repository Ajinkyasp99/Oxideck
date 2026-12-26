package dev.oxideck.app.alerts

import android.app.ForegroundServiceStartNotAllowedException
import android.app.NotificationManager
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import dev.oxideck.app.app
import dev.oxideck.app.link.LinkState
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.launch

/** Keeps the connection open while the app is not on the screen, so alerts arrive. */
class LinkService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val rules = AlertRules()

    override fun onBind(intent: Intent?) = null

    override fun onCreate() {
        super.onCreate()
        val laptop = app.laptop
        startForeground(
            Notifications.CONNECTION_ID,
            Notifications.connection(this, laptop.state.value, laptop.saved.value?.name.orEmpty()),
            ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE,
        )
        scope.launch {
            combine(laptop.state, laptop.saved) { state, saved -> state to saved }.collect { (state, saved) ->
                if (saved == null || state == LinkState.NotPaired || state == LinkState.Removed) {
                    stopSelf()
                } else {
                    getSystemService(NotificationManager::class.java).notify(
                        Notifications.CONNECTION_ID,
                        Notifications.connection(this@LinkService, state, saved.name),
                    )
                }
            }
        }
        scope.launch {
            laptop.tasks.collect { tasks ->
                rules.update(tasks).forEach { Notifications.apply(this@LinkService, it) }
            }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int) = START_STICKY

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }

    companion object {
        /** Does nothing if there is no laptop, or if it already runs. */
        fun start(context: Context) {
            if (context.app.laptop.saved.value == null) return
            try {
                context.startForegroundService(Intent(context, LinkService::class.java))
            } catch (_: ForegroundServiceStartNotAllowedException) {
                // Android only allows it from the screen or after a restart. The next start will do.
            }
        }
    }
}

/** Starts listening again after the device was restarted or the app was updated. */
class StartReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action in setOf(Intent.ACTION_BOOT_COMPLETED, Intent.ACTION_MY_PACKAGE_REPLACED)) {
            LinkService.start(context)
        }
    }
}
