package dev.oxideck.app

import android.app.Application
import android.content.Context
import dev.oxideck.app.alerts.Notifications
import dev.oxideck.app.files.Transfers
import dev.oxideck.app.link.Laptop
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob

class OxiDeckApp : Application() {
    override fun onCreate() {
        super.onCreate()
        Notifications.createChannels(this)
    }

    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    val laptop by lazy { Laptop(this, scope) }
    val transfers by lazy { Transfers(this, laptop, scope) }
}

val Context.app get() = applicationContext as OxiDeckApp
