package dev.oxideck.app.screen

import android.content.Context
import android.text.InputType
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager

/** An invisible view that opens the phone's keyboard and passes on every key at once. */
class KeyboardView(context: Context) : View(context) {
    var onText: (String) -> Unit = {}
    var onKey: (String) -> Unit = {}

    /** A key pressed together with others, such as Ctrl and C on a real keyboard. */
    var onKeys: (List<String>) -> Unit = {}

    private val keyboard = context.getSystemService(InputMethodManager::class.java)

    init {
        isFocusable = true
        isFocusableInTouchMode = true
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        post {
            requestFocus()
            keyboard.showSoftInput(this, 0)
        }
    }

    fun hide() {
        keyboard.hideSoftInputFromWindow(windowToken, 0)
    }

    override fun onCheckIsTextEditor() = true

    override fun onCreateInputConnection(info: EditorInfo): InputConnection {
        // This type makes keyboards send each letter at once instead of suggesting whole words.
        // With several lines, they show a real Enter key instead of "Done" or "Next".
        info.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD or
            InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS or InputType.TYPE_TEXT_FLAG_MULTI_LINE
        info.imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI or
            EditorInfo.IME_FLAG_NO_ENTER_ACTION
        return Connection()
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        val character = event.getUnicodeChar(event.metaState and KeyEvent.META_SHIFT_MASK)
            .takeIf { it > 0 }?.let { String(Character.toChars(it)) }
        val name = KEYS[keyCode]
        // Only a real keyboard connected to this device can hold these.
        val held = buildList {
            if (event.isCtrlPressed) add("ctrl")
            if (event.isAltPressed) add("alt")
            if (event.isShiftPressed && (name != null || isNotEmpty())) add("shift")
        }
        when {
            name == null && character == null -> return super.onKeyDown(keyCode, event)
            held.isNotEmpty() -> onKeys(held + (name ?: character!!))
            name != null -> onKey(name)
            else -> onText(character!!)
        }
        return true
    }

    private inner class Connection : BaseInputConnection(this, false) {
        /** Text the keyboard may still change, already sent to the laptop. */
        private var composing = ""

        override fun commitText(text: CharSequence, newCursorPosition: Int): Boolean {
            replaceComposing(text.toString())
            composing = ""
            return true
        }

        override fun setComposingText(text: CharSequence, newCursorPosition: Int): Boolean {
            replaceComposing(text.toString())
            return true
        }

        override fun finishComposingText(): Boolean {
            composing = ""
            return true
        }

        override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
            repeat(beforeLength) { onKey("backspace") }
            repeat(afterLength) { onKey("delete") }
            return true
        }

        override fun performEditorAction(actionCode: Int): Boolean {
            onKey("enter")
            return true
        }

        private fun replaceComposing(new: String) {
            val same = composing.commonPrefixWith(new).length
            repeat(composing.length - same) { onKey("backspace") }
            // Enter goes the same way as from the other keys, so held keys such as Ctrl count for it.
            new.substring(same).split('\n').forEachIndexed { line, text ->
                if (line > 0) onKey("enter")
                if (text.isNotEmpty()) onText(text)
            }
            composing = new
        }
    }

    private companion object {
        val KEYS = mapOf(
            KeyEvent.KEYCODE_DEL to "backspace",
            KeyEvent.KEYCODE_FORWARD_DEL to "delete",
            KeyEvent.KEYCODE_ENTER to "enter",
            KeyEvent.KEYCODE_NUMPAD_ENTER to "enter",
            KeyEvent.KEYCODE_TAB to "tab",
            KeyEvent.KEYCODE_ESCAPE to "escape",
            KeyEvent.KEYCODE_DPAD_LEFT to "left",
            KeyEvent.KEYCODE_DPAD_RIGHT to "right",
            KeyEvent.KEYCODE_DPAD_UP to "up",
            KeyEvent.KEYCODE_DPAD_DOWN to "down",
            KeyEvent.KEYCODE_MOVE_HOME to "home",
            KeyEvent.KEYCODE_MOVE_END to "end",
            KeyEvent.KEYCODE_PAGE_UP to "page_up",
            KeyEvent.KEYCODE_PAGE_DOWN to "page_down",
        )
    }
}
