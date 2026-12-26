package dev.oxideck.app.ui

import android.Manifest
import android.annotation.SuppressLint
import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.os.PowerManager
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import androidx.lifecycle.compose.LifecycleResumeEffect

/** Asks for what alerts need, one thing at a time, until everything is allowed. */
@SuppressLint("BatteryLife") // keeping a connection to a paired device is what this app is for
@Composable
fun AlertSetup() {
    val context = LocalContext.current
    var notify by remember { mutableStateOf(mayNotify(context)) }
    var background by remember { mutableStateOf(mayRunInBackground(context)) }
    LifecycleResumeEffect(Unit) {
        notify = mayNotify(context)
        background = mayRunInBackground(context)
        onPauseOrDispose {}
    }
    val ask = rememberLauncherForActivityResult(RequestPermission()) { allowed ->
        notify = allowed
        if (!allowed) {
            // After two refusals Android doesn't ask any more.
            val settings = Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
            context.startActivity(settings)
        }
    }
    when {
        !notify -> Ask(
            "Get alerts from your agents",
            "OxiDeck can tell you when Claude or Codex needs an answer or is done.",
        ) { ask.launch(Manifest.permission.POST_NOTIFICATIONS) }
        !background -> Ask(
            "Keep alerts coming with the screen off",
            "Android pauses the connection after a while unless you allow this.",
        ) {
            val uri = "package:${context.packageName}".toUri()
            context.startActivity(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, uri))
        }
    }
}

@Composable
private fun Ask(title: String, text: String, onAllow: () -> Unit) {
    Card(colors = CardDefaults.cardColors(MaterialTheme.colorScheme.surfaceContainer)) {
        Column(Modifier.fillMaxWidth().padding(16.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            Text(text, Modifier.padding(top = 4.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
            TextButton(onAllow) { Text("Turn on") }
        }
    }
}

private fun mayNotify(context: Context) =
    context.getSystemService(NotificationManager::class.java).areNotificationsEnabled()

private fun mayRunInBackground(context: Context) =
    context.getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(context.packageName)
