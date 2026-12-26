package dev.oxideck.app.ui

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.os.Build
import android.provider.Settings
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect

/** Leads through the settings that let the laptop show and control this device. */
@Composable
fun ControlScreen(onBack: () -> Unit) {
    val context = LocalContext.current
    var unlocked by remember { mutableStateOf(hasDeveloperOptions(context)) }
    LifecycleResumeEffect(Unit) {
        unlocked = hasDeveloperOptions(context)
        onPauseOrDispose {}
    }
    val xiaomi = Build.MANUFACTURER.equals("Xiaomi", ignoreCase = true)

    Page("Control from the laptop", onBack) {
        Column(
            Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(bottom = 20.dp)
                .widthIn(max = 640.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            if (!unlocked) {
                Step(
                    "First, unlock Developer options",
                    "Tap the button, then tap ${if (xiaomi) "OS version" else "Build number"} 7 times. " +
                        "Then come back here.",
                    "Open About this device",
                ) { open(context, Settings.ACTION_DEVICE_INFO_SETTINGS) }
                return@Column
            }
            Step(
                "1. Turn on Wireless debugging",
                "It is in Developer options, further down. Android turns it off after a restart or when the Wi-Fi " +
                    "changes, so you need this step again then.",
                "Open Developer options",
            ) { open(context, Settings.ACTION_APPLICATION_DEVELOPMENT_SETTINGS) }
            Step(
                "2. On the laptop, click Show",
                "Open the OxiDeck menu in the top bar and choose Show phone or Show tablet. This device appears in " +
                    "a window, and the laptop's mouse and keyboard work in it.",
            )
            Step(
                "Only the first time: allow this laptop",
                "The laptop asks for a code. Here, tap the words Wireless debugging, then Pair device with pairing " +
                    "code, and type that code on the laptop. Leave the code open until it worked.",
            )
            if (xiaomi) {
                Step(
                    "For the best mouse control",
                    "Also turn on USB debugging (Security settings) in Developer options, then restart this " +
                        "device. Without it, the mouse stays inside the window until you press the left Alt key.",
                )
            }
        }
    }
}

@Composable
private fun Step(title: String, text: String, button: String? = null, onClick: () -> Unit = {}) {
    Card(colors = CardDefaults.cardColors(MaterialTheme.colorScheme.surfaceContainer)) {
        Column(Modifier.fillMaxWidth().padding(16.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            Text(text, Modifier.padding(top = 4.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (button != null) Button(onClick, Modifier.padding(top = 12.dp)) { Text(button) }
        }
    }
}

private fun hasDeveloperOptions(context: Context) =
    Settings.Global.getInt(context.contentResolver, Settings.Global.DEVELOPMENT_SETTINGS_ENABLED, 0) == 1

private fun open(context: Context, page: String) = try {
    context.startActivity(Intent(page))
} catch (_: ActivityNotFoundException) {
    context.startActivity(Intent(Settings.ACTION_SETTINGS))
}
