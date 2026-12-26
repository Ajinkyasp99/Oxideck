package dev.oxideck.app

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.os.PersistableBundle
import androidx.activity.ComponentActivity
import androidx.compose.material3.Text
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import dev.oxideck.app.ui.sendCopied
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test

class SendCopiedTest {
    // Android only lets the app in front read what was copied.
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private val sent = mutableListOf<String>()

    @Before
    fun show() {
        compose.setContent { Text("in front") }
        compose.waitUntil(5_000) { compose.activity.hasWindowFocus() }
    }

    private fun copyAndSend(text: String, password: Boolean): String? = compose.runOnUiThread {
        val clip = ClipData.newPlainText("test", text)
        if (password) {
            clip.description.extras =
                PersistableBundle().apply { putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true) }
        }
        compose.activity.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
        sendCopied(compose.activity, onText = { sent += it })
    }

    @Test
    fun aCopiedTextIsSent() {
        assertEquals(null, copyAndSend("hello", password = false))
        assertEquals(listOf("hello"), sent)
    }

    @Test
    fun aCopiedPasswordIsNotSent() {
        assertEquals("This is marked as a password, so it was not sent.", copyAndSend("hunter2", password = true))
        assertEquals(emptyList<String>(), sent)
    }
}
