package dev.oxideck.app.ui

import android.os.SystemClock
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import dev.oxideck.app.R
import dev.oxideck.app.app
import dev.oxideck.app.link.FromHub
import dev.oxideck.app.link.HubSocket
import dev.oxideck.app.link.LinkState
import dev.oxideck.app.link.Task
import dev.oxideck.app.link.ToHub
import java.io.IOException
import kotlin.math.abs
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

private val KEYS = listOf(
    "escape" to "Esc", "tab" to "Tab", "interrupt" to "Ctrl+C", "up" to "↑", "down" to "↓",
    "backtab" to "Shift+Tab",
)

/** An agent started with `deck`. */
@Composable
fun SessionScreen(id: String, onBack: (() -> Unit)?) {
    val laptop = LocalContext.current.app.laptop
    val sessions by laptop.sessions.collectAsStateWithLifecycle()
    val tasks by laptop.tasks.collectAsStateWithLifecycle()
    val title = sessions.find { it.id == id }?.let(::label) ?: "Agent"
    TerminalScreen(title, ToHub.OpenSession(id), tasks.find { it.session == id && it.approvals.isNotEmpty() }, onBack)
}

/** One of OxiShell's terminals. */
@Composable
fun PaneScreen(id: Long, title: String, onBack: (() -> Unit)?) {
    val tasks by LocalContext.current.app.laptop.tasks.collectAsStateWithLifecycle()
    TerminalScreen(title, ToHub.OpenPane(id), tasks.find { it.pane == id && it.approvals.isNotEmpty() }, onBack)
}

/**
 * A terminal's recent output and a box to reply. An agent is shown as a chat, everything else as it is,
 * with some keys. [open] is what connects to it, and [asking] its task if it waits for permission.
 */
@Composable
private fun TerminalScreen(title: String, open: ToHub, asking: Task?, onBack: (() -> Unit)?) {
    val laptop = LocalContext.current.app.laptop
    val state by laptop.state.collectAsStateWithLifecycle()
    val connected = state is LinkState.Connected
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val scope = rememberCoroutineScope()
    var socket by remember(open) { mutableStateOf<HubSocket?>(null) }
    var text by remember(open) { mutableStateOf<String?>(null) }
    var chat by remember(open) { mutableStateOf<Conversation?>(null) }
    var isAgent by remember(open) { mutableStateOf(false) }
    var lastAgent by remember(open) { mutableLongStateOf(0) }
    // Nothing until the user picks one.
    var asChat by rememberSaveable(open.toString()) { mutableStateOf<Boolean?>(null) }
    var picking by remember(open) { mutableStateOf<Int?>(null) }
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
    LaunchedEffect(text) {
        val read = withContext(Dispatchers.Default) { readConversation(text ?: return@withContext null) } ?: return@LaunchedEffect
        // An agent hides its prompt for a moment while it redraws, and for longer in its own menus.
        val now = SystemClock.elapsedRealtime()
        if (read.isAgent) lastAgent = now else if (isAgent) delay(lastAgent + MENU_MS - now)
        isAgent = read.isAgent
        chat = read
    }

    fun press(key: String) = socket?.send(ToHub.Press(key)) ?: Unit

    fun send() {
        val current = socket ?: return
        if (reply.isBlank()) return
        problem = null
        current.send(ToHub.Reply(reply))
        reply = ""
    }

    /** Moves to the option and only presses Enter once the laptop shows that it is the picked one. */
    fun pick(index: Int) {
        val menu = chat?.menu ?: return
        picking = index
        problem = null
        scope.launch {
            repeat(abs(index - menu.selected)) {
                press(if (index > menu.selected) "down" else "up")
                delay(KEY_PAUSE)
            }
            val moved = withTimeoutOrNull(ANSWER_MS) {
                snapshotFlow { chat?.menu }.first { it == menu.copy(selected = index) }
            }
            if (moved != null) {
                press("enter")
                withTimeoutOrNull(ANSWER_MS) { snapshotFlow { chat?.menu }.first { it != moved } }
            } else {
                problem = "That didn't work. Try again, or answer it in Terminal."
            }
            picking = null
        }
    }

    val read = chat
    val showsChat = asChat ?: isAgent
    Page(
        title,
        onBack,
        actions = { if (isAgent || asChat != null) ViewSwitch(showsChat) { asChat = it } },
        subtitle = { if (isAgent && read != null) AgentState(read, asking != null, connected, ended) },
    ) {
        when {
            read == null -> Text(
                if (connected) "Loading…" else "Not connected",
                Modifier.weight(1f).padding(20.dp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            showsChat -> ChatView(read, asking, connected, Modifier.weight(1f), picking, ::pick)
            else -> TerminalText(text.orEmpty(), Modifier.weight(1f))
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
        Column(
            Modifier.align(Alignment.CenterHorizontally).widthIn(max = READABLE + 24.dp).imePadding()
                .padding(start = 12.dp, end = 12.dp, top = 8.dp, bottom = 8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            // Enter would pick the option that is marked right now, whatever the message says.
            if (showsChat && (asking != null || read?.menu != null)) return@Column
            if (!showsChat && read != null) Keys(enabled = socket != null, ::press)
            MessageBox(
                reply,
                { reply = it },
                enabled = socket != null,
                onSend = ::send,
                onStop = if (showsChat && read?.busy != null) ({ press("escape") }) else null,
            )
        }
    }
}

/** Narrower than Material's own switch, which would leave no room for the title on a phone. */
@Composable
private fun ViewSwitch(chat: Boolean, onChange: (Boolean) -> Unit) {
    val colors = MaterialTheme.colorScheme
    Row(
        Modifier.padding(end = 8.dp).clip(CircleShape).background(colors.surfaceContainer).selectableGroup(),
    ) {
        listOf(true to "Chat", false to "Terminal").forEach { (value, label) ->
            val selected = chat == value
            Box(
                Modifier.height(48.dp).selectable(selected, role = Role.RadioButton) { onChange(value) }.padding(4.dp)
                    .clip(CircleShape).background(if (selected) colors.secondaryContainer else Color.Transparent)
                    .fillMaxHeight().padding(horizontal = 12.dp),
                Alignment.Center,
            ) {
                Text(
                    label,
                    style = MaterialTheme.typography.labelMedium,
                    color = if (selected) colors.onSecondaryContainer else colors.onSurfaceVariant,
                )
            }
        }
    }
}

@Composable
private fun AgentState(chat: Conversation, asks: Boolean, connected: Boolean, ended: Boolean) {
    val colors = MaterialTheme.colorScheme
    val (word, color) = when {
        ended -> "Closed" to colors.outline
        !connected -> "Not connected" to colors.outline
        asks || chat.menu != null -> "Needs you" to colors.primary
        chat.busy != null -> "Working" to colors.primary
        else -> "Ready" to Good
    }
    Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
        Dot(color)
        Quiet(listOfNotNull(word, chat.mode).joinToString(" · "))
    }
}

/** The text as the laptop shows it. Follows new output, unless the user scrolled up to read. */
@Composable
private fun TerminalText(text: String, modifier: Modifier) {
    val scroll = rememberScrollState()
    var following by remember { mutableStateOf(true) }
    LaunchedEffect(scroll.isScrollInProgress) {
        if (!scroll.isScrollInProgress) following = scroll.maxValue - scroll.value < NEAR_END
    }
    LaunchedEffect(text, scroll.maxValue) { if (following) scroll.scrollTo(scroll.maxValue) }
    Column(modifier.fillMaxWidth().verticalScroll(scroll).padding(horizontal = 16.dp)) {
        SelectionContainer {
            Text(fitForPhone(text), fontFamily = FontFamily.Monospace, fontSize = 12.sp, lineHeight = 17.sp)
        }
    }
}

@Composable
private fun Keys(enabled: Boolean, onPress: (String) -> Unit) = Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
    Row(
        Modifier.weight(1f).horizontalScroll(rememberScrollState()),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        KEYS.forEach { (key, label) -> KeyButton(label, enabled = enabled) { onPress(key) } }
    }
    KeyButton("Enter", Modifier.width(76.dp), held = true, enabled = enabled) { onPress("enter") }
}

/** [onStop] is there while an agent works. */
@Composable
private fun MessageBox(
    text: String,
    onChange: (String) -> Unit,
    enabled: Boolean,
    onSend: () -> Unit,
    onStop: (() -> Unit)?,
) = Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.Bottom) {
    OutlinedTextField(
        text,
        onChange,
        // Enter on a real keyboard sends. With Shift it starts a new line.
        Modifier.weight(1f).onPreviewKeyEvent {
            val sends = it.key == Key.Enter && !it.isShiftPressed
            if (sends && it.type == KeyEventType.KeyDown) onSend()
            sends
        },
        placeholder = { Text("Message") },
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
        keyboardActions = KeyboardActions { if (text.isNotBlank()) onSend() },
        maxLines = 6,
        textStyle = MaterialTheme.typography.bodyLarge,
        shape = RoundedCornerShape(26.dp),
        colors = OutlinedTextFieldDefaults.colors(
            unfocusedContainerColor = MaterialTheme.colorScheme.surfaceContainer,
            focusedContainerColor = MaterialTheme.colorScheme.surfaceContainer,
            unfocusedBorderColor = MaterialTheme.colorScheme.outlineVariant,
        ),
    )
    val button = Modifier.padding(bottom = 4.dp).size(48.dp)
    if (onStop != null) FilledTonalIconButton(onStop, button, enabled) { AppIcon(R.drawable.ic_stop, "Stop") }
    if (onStop == null || text.isNotBlank()) {
        FilledIconButton(onSend, button, enabled && text.isNotBlank()) { AppIcon(R.drawable.ic_send, "Send") }
    }
}

/** Lines drawn across the laptop's terminal and its empty rows would push the text off this screen. */
internal fun fitForPhone(text: String) =
    // Phones have no sign for the arrow that Claude Code uses here.
    text.replace('⏵', '▸').replace(LONG_RULE) { it.value.take(MAX_RULE) }.replace(EMPTY_ROWS, "\n\n")

private const val MAX_RULE = 24
private val LONG_RULE = Regex("""([─━═_\-▔▁])\1{$MAX_RULE,}""")
private val EMPTY_ROWS = Regex("""\n(\s*\n){2,}""")
private const val RETRY_MS = 1_000L
private const val MENU_MS = 2_000L
private const val KEY_PAUSE = 80L
private const val ANSWER_MS = 3_000L
private const val NEAR_END = 80
