package dev.oxideck.app.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import dev.oxideck.app.R
import dev.oxideck.app.app
import dev.oxideck.app.link.FromHub
import dev.oxideck.app.link.HubSocket
import dev.oxideck.app.link.LinkState
import dev.oxideck.app.link.ToHub
import kotlinx.coroutines.delay
import java.io.IOException

private val KEYS = listOf(
    "escape" to "Esc", "tab" to "Tab", "interrupt" to "Ctrl+C", "up" to "↑", "down" to "↓",
    "backtab" to "Shift+Tab",
)

/** An agent started with `deck`. */
@Composable
fun SessionScreen(id: String, onBack: (() -> Unit)?) {
    val sessions by LocalContext.current.app.laptop.sessions.collectAsStateWithLifecycle()
    val title = sessions.find { it.id == id }?.let(::label) ?: "Agent"
    TerminalScreen(title, ToHub.OpenSession(id), onBack)
}

/** One of OxiShell's terminals. */
@Composable
fun PaneScreen(id: Long, title: String, onBack: () -> Unit) = TerminalScreen(title, ToHub.OpenPane(id), onBack)

/** A terminal's recent output, a box to reply and some keys. [open] is what connects to it. */
@Composable
private fun TerminalScreen(title: String, open: ToHub, onBack: (() -> Unit)?) {
    val laptop = LocalContext.current.app.laptop
    val state by laptop.state.collectAsStateWithLifecycle()
    val connected = state is LinkState.Connected
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    var socket by remember(open) { mutableStateOf<HubSocket?>(null) }
    var text by remember(open) { mutableStateOf("") }
    var ended by remember(open) { mutableStateOf(false) }
    var canType by remember(open) { mutableStateOf(true) }
    var problem by remember(open) { mutableStateOf<String?>(null) }
    var reply by rememberSaveable(open.toString()) { mutableStateOf("") }

    LaunchedEffect(open, connected) {
        if (!connected) return@LaunchedEffect
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (!ended) {
                try {
                    laptop.openConnection().use { opened ->
                        opened.send(open)
                        socket = opened
                        while (!ended) {
                            when (val message = opened.receiveMessage()) {
                                is FromHub.SessionText -> text = message.text
                                is FromHub.PaneOpened -> canType = message.canType
                                is FromHub.Error -> problem = message.message
                                FromHub.SessionEnded -> ended = true
                                else -> Unit
                            }
                        }
                    }
                } catch (_: IOException) {
                    delay(RETRY_MS)
                } finally {
                    socket = null
                }
            }
        }
    }

    val scroll = rememberScrollState()
    // Follows new output, unless the user scrolled up to read.
    var following by remember(open) { mutableStateOf(true) }
    LaunchedEffect(scroll.isScrollInProgress) {
        if (!scroll.isScrollInProgress) following = scroll.maxValue - scroll.value < NEAR_END
    }
    LaunchedEffect(text, scroll.maxValue) { if (following) scroll.scrollTo(scroll.maxValue) }

    fun send() {
        val current = socket ?: return
        if (reply.isBlank()) return
        problem = null
        current.send(ToHub.Reply(reply))
        reply = ""
        following = true
    }

    Page(title, onBack) {
        Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(scroll).padding(horizontal = 12.dp)) {
            SelectionContainer {
                Text(fitForPhone(text), fontFamily = FontFamily.Monospace, fontSize = 12.sp, lineHeight = 16.sp)
            }
        }
        if (ended) {
            Text("This was closed on the laptop.", Modifier.padding(20.dp))
            return@Page
        }
        if (!canType) {
            Text(
                "To type here, open OxiShell's settings on the laptop and turn on \"Allow oxi send to type into " +
                    "panes\". Then open this page again.",
                Modifier.padding(20.dp),
            )
            return@Page
        }
        problem?.let { Text(it, Modifier.padding(horizontal = 20.dp), color = MaterialTheme.colorScheme.error) }
        Column(Modifier.imePadding()) {
            Row(
                Modifier.padding(start = 12.dp, end = 12.dp, bottom = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                fun press(key: String) = socket?.send(ToHub.Press(key)) ?: Unit
                Row(
                    Modifier.weight(1f).horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    KEYS.forEach { (key, label) -> KeyButton(label, enabled = socket != null) { press(key) } }
                }
                KeyButton("Enter", Modifier.width(76.dp), held = true, enabled = socket != null) { press("enter") }
            }
            Row(
                Modifier.fillMaxWidth().padding(start = 12.dp, end = 12.dp, bottom = 8.dp),
                verticalAlignment = Alignment.Bottom,
            ) {
                OutlinedTextField(
                    reply,
                    { reply = it },
                    // Enter on a real keyboard sends. With Shift it starts a new line.
                    Modifier.weight(1f).onPreviewKeyEvent {
                        val sends = it.key == Key.Enter && !it.isShiftPressed
                        if (sends && it.type == KeyEventType.KeyDown) send()
                        sends
                    },
                    placeholder = { Text("Reply") },
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                    keyboardActions = KeyboardActions { if (reply.isNotBlank()) send() },
                    maxLines = 6,
                    textStyle = MaterialTheme.typography.bodyLarge,
                )
                FilledIconButton(
                    ::send,
                    Modifier.padding(start = 8.dp, bottom = 4.dp),
                    enabled = socket != null && reply.isNotBlank(),
                ) { AppIcon(R.drawable.ic_send, "Send") }
            }
        }
    }
}

/** Lines drawn across the laptop's terminal and its empty rows would push the text off this screen. */
internal fun fitForPhone(text: String) =
    text.replace(LONG_RULE) { it.value.take(MAX_RULE) }.replace(EMPTY_ROWS, "\n\n")

private const val MAX_RULE = 24
private val LONG_RULE = Regex("""([─━═_\-▔▁])\1{$MAX_RULE,}""")
private val EMPTY_ROWS = Regex("""\n(\s*\n){2,}""")
private const val RETRY_MS = 1_000L
private const val NEAR_END = 80
