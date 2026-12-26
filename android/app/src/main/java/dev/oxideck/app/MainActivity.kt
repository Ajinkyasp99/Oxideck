package dev.oxideck.app

import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.IntentCompat
import dev.oxideck.app.alerts.LinkService
import dev.oxideck.app.link.LinkState
import dev.oxideck.app.ui.OxiDeckTheme
import dev.oxideck.app.ui.Root

/** What another app wants to send to the laptop: files or a text. */
data class Shared(val files: List<Uri>, val text: String?)

class MainActivity : ComponentActivity() {
    private var shared by mutableStateOf<Shared?>(null)

    /** Goes up each time an alert was tapped. */
    private var alertsOpened by mutableIntStateOf(0)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // The app is always dark, so the system bar icons must always be light.
        val bars = SystemBarStyle.dark(Color.TRANSPARENT)
        enableEdgeToEdge(statusBarStyle = bars, navigationBarStyle = bars)
        // After a restart by the system, the old intent comes again.
        if (savedInstanceState == null) takeShared(intent)
        setContent {
            OxiDeckTheme {
                Root(alertsOpened, shared, onSharedDone = { shared = null })
            }
        }
    }

    override fun onStart() {
        super.onStart()
        LinkService.start(this)
        // Don't make the user wait for the next try.
        if (app.laptop.state.value == LinkState.LaptopNotFound) app.laptop.retry()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (intent.action == SHOW_TASKS) alertsOpened++
        takeShared(intent)
    }

    private fun takeShared(intent: Intent) {
        val extra = Intent.EXTRA_STREAM
        val uris = when (intent.action) {
            Intent.ACTION_SEND -> listOfNotNull(IntentCompat.getParcelableExtra(intent, extra, Uri::class.java))
            Intent.ACTION_SEND_MULTIPLE ->
                IntentCompat.getParcelableArrayListExtra(intent, extra, Uri::class.java).orEmpty()
            else -> return
        }
        // Another app must not make this one hand over its own private files.
        val files = uris.filter { it.scheme == "content" && it.authority?.startsWith(packageName) != true }
        val text = intent.getStringExtra(Intent.EXTRA_TEXT)?.takeIf { files.isEmpty() && it.isNotBlank() }
        if (files.isNotEmpty() || text != null) shared = Shared(files, text)
    }

    companion object {
        const val SHOW_TASKS = "dev.oxideck.app.SHOW_TASKS"
    }
}
