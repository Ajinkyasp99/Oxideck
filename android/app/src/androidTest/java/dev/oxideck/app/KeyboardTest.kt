package dev.oxideck.app

import android.text.InputType
import android.view.KeyEvent
import android.view.inputmethod.EditorInfo
import androidx.test.platform.app.InstrumentationRegistry
import dev.oxideck.app.screen.KeyboardView
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Test

class KeyboardTest {
    private val typed = mutableListOf<String>()

    private fun <T> withKeyboard(test: KeyboardView.() -> T): T {
        var result: Result<T>? = null
        InstrumentationRegistry.getInstrumentation().run {
            runOnMainSync {
                val view = KeyboardView(targetContext)
                view.onText = { typed += it }
                view.onKey = { typed += "<$it>" }
                result = runCatching { view.test() }
            }
        }
        return result!!.getOrThrow()
    }

    @Test
    fun keyboardsShowARealEnterKey() = withKeyboard {
        val info = EditorInfo()
        onCreateInputConnection(info)

        // Without this, keyboards show "Done" or "Next" in its place.
        assertNotEquals(0, info.inputType and InputType.TYPE_TEXT_FLAG_MULTI_LINE)
        assertNotEquals(0, info.imeOptions and EditorInfo.IME_FLAG_NO_ENTER_ACTION)
    }

    /** Keyboards differ in how they send Enter. */
    @Test
    fun everyKindOfEnterReachesTheLaptop() {
        withKeyboard {
            val connection = onCreateInputConnection(EditorInfo())
            connection.commitText("ls", 1)
            connection.commitText("\n", 1)
            connection.performEditorAction(EditorInfo.IME_ACTION_DONE)
            onKeyDown(KeyEvent.KEYCODE_ENTER, KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER))
        }
        assertEquals(listOf("ls", "<enter>", "<enter>", "<enter>"), typed)
    }
}
