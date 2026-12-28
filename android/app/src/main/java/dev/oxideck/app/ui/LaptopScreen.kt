package dev.oxideck.app.ui

import android.view.WindowManager
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.AndroidEmbeddedExternalSurface
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentSize
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toSize
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.currentStateAsState
import dev.oxideck.app.R
import dev.oxideck.app.app
import dev.oxideck.app.link.HubSocket
import dev.oxideck.app.link.Monitor
import dev.oxideck.app.link.Quality
import dev.oxideck.app.link.ScreenEnd
import dev.oxideck.app.link.ToHub
import dev.oxideck.app.screen.KeyboardView
import dev.oxideck.app.screen.ScreenEndedException
import dev.oxideck.app.screen.View
import dev.oxideck.app.screen.controlLaptop
import dev.oxideck.app.screen.playScreen
import java.io.IOException
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

/** Keys to hold down for the next key press. */
private val MODIFIERS = listOf("ctrl" to "Ctrl", "alt" to "Alt", "shift" to "Shift", "super" to "Super")

private val FIRST_KEYS = listOf("escape" to "Esc", "tab" to "Tab")

private val MORE_KEYS = listOf(
    "up" to "↑", "down" to "↓", "left" to "←", "right" to "→", "home" to "Home", "end" to "End",
    "page_up" to "PgUp", "page_down" to "PgDn", "delete" to "Del",
)

private val SHORTCUTS = listOf(
    "Copy" to listOf("ctrl", "c"),
    "Paste" to listOf("ctrl", "v"),
    "Undo" to listOf("ctrl", "z"),
    "Save" to listOf("ctrl", "s"),
    "Select all" to listOf("ctrl", "a"),
    "Next window" to listOf("alt", "tab"),
    "Close window" to listOf("alt", "f4"),
    "Show all windows" to listOf("super"),
    "Open a terminal" to listOf("ctrl", "alt", "t"),
)

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun LaptopScreen(onBack: () -> Unit) {
    val laptop = LocalContext.current.app.laptop
    var quality by rememberSaveable { mutableStateOf(Quality.Medium) }
    var monitor by rememberSaveable { mutableStateOf<String?>(null) }
    var monitors by remember { mutableStateOf(emptyList<Monitor>()) }
    var touchpad by rememberSaveable { mutableStateOf(false) }
    var keyboard by rememberSaveable { mutableStateOf(false) }
    // Opened by a tap on a text field, so a tap somewhere else closes it again.
    var openedByTap by rememberSaveable { mutableStateOf(false) }
    var held by remember { mutableStateOf(emptySet<String>()) }

    var socket by remember { mutableStateOf<HubSocket?>(null) }
    var picture by remember { mutableStateOf(Size.Zero) }
    var space by remember { mutableStateOf(Size.Zero) }
    var view by remember { mutableStateOf<View?>(null) }
    var pointer by remember { mutableStateOf(Offset(0.5f, 0.5f)) }
    var stopped by remember { mutableStateOf<String?>(null) }

    val margin = with(LocalDensity.current) { 48.dp.toPx() }

    FullScreen()
    // Back closes only the device's keyboard, which has to be noticed to open it again later.
    val keyboardVisible = WindowInsets.isImeVisible
    var wasVisible by remember { mutableStateOf(false) }
    LaunchedEffect(keyboardVisible) {
        if (wasVisible && !keyboardVisible) keyboard = false
        wasVisible = keyboardVisible
    }
    // Two monitors can have the same size, so the size alone doesn't tell that the picture is another one.
    LaunchedEffect(space, picture, monitor) {
        view = if (space.minDimension > 0 && picture.minDimension > 0) {
            (view?.copy(picture = picture) ?: View(space, picture)).withSpace(space, pointer, margin)
        } else {
            null
        }
    }

    fun send(message: ToHub) {
        socket?.send(message)
    }

    fun show(chosen: String?) {
        if (chosen == monitor) return
        monitor = chosen
        // The old picture and its zoom mean nothing on another monitor.
        picture = Size.Zero
        view = null
        pointer = Offset(0.5f, 0.5f)
        send(ToHub.SetMonitor(chosen))
    }

    fun press(key: String) {
        send(ToHub.Keys(MODIFIERS.map { it.first }.filter { it in held } + key))
        held = emptySet()
    }

    fun type(text: String) {
        if (held.isEmpty()) send(ToHub.Text(text)) else text.forEach { press(it.toString()) }
    }

    val menus = @Composable {
        if (monitors.size > 1) {
            val choices = listOf(null) + monitors.map { it.name }
            Menu(monitorLabel(monitor), choices.map(::monitorLabel)) { show(choices[it]) }
        }
        Menu("Shortcuts", SHORTCUTS.map { it.first }) { send(ToHub.Keys(SHORTCUTS[it].second)) }
        Menu(quality.name, Quality.entries.map { it.name }) {
            quality = Quality.entries[it]
            send(ToHub.SetQuality(quality))
        }
    }
    // A phone on its side has no height to spare, so everything goes into one row.
    val low = LocalWindowInfo.current.containerDpSize.height < 480.dp

    Column(Modifier.fillMaxSize().background(Color.Black).safeDrawingPadding().imePadding()) {
        if (!low) {
            Row(
                Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.background).padding(4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(onBack) { AppIcon(R.drawable.ic_back, "Back") }
                Text("Screen", Modifier.weight(1f), style = MaterialTheme.typography.titleLarge)
                menus()
            }
        }
        Box(
            Modifier.weight(1f).fillMaxWidth().clipToBounds().onSizeChanged { space = it.toSize() }
                .pointerInput(touchpad) {
                    controlLaptop(
                        touchpad = touchpad,
                        view = { view },
                        onView = { view = it },
                        pointer = { pointer },
                        onPointer = {
                            pointer = it
                            send(ToHub.MoveTo(it.x, it.y))
                            if (touchpad) view = view?.showing(it, margin)
                        },
                        send = ::send,
                    )
                },
        ) {
            // Nobody should watch or control the laptop while this device is locked or put away.
            val visible = LocalLifecycleOwner.current.lifecycle.currentStateAsState().value
                .isAtLeast(Lifecycle.State.STARTED)
            if (visible && stopped == null) {
                val area = view?.area
                val density = LocalDensity.current
                // The surface must exist before the picture size is known. requiredSize lets a
                // zoomed picture be larger than the space.
                val place = if (area == null) {
                    Modifier.size(1.dp)
                } else {
                    Modifier.offset { IntOffset(area.left.roundToInt(), area.top.roundToInt()) }
                        .wrapContentSize(Alignment.TopStart, unbounded = true)
                        .requiredSize(with(density) { DpSize(area.width.toDp(), area.height.toDp()) })
                }
                AndroidEmbeddedExternalSurface(place) {
                    onSurface { surface, _, _ ->
                        var failures = 0
                        while (true) {
                            try {
                                withContext(Dispatchers.IO) { laptop.openConnection() }.use { opened ->
                                    opened.send(ToHub.StartScreen(quality, monitor))
                                    socket = opened
                                    playScreen(
                                        opened,
                                        surface,
                                        onStarted = {
                                            failures = 0
                                            // All of them again, if the chosen one was unplugged.
                                            if (monitor != it.monitor) view = null
                                            monitor = it.monitor
                                            monitors = it.monitors
                                            picture = Size(it.width.toFloat(), it.height.toFloat())
                                        },
                                        onTextField = { focused ->
                                            if (focused != keyboard && (focused || openedByTap)) {
                                                keyboard = focused
                                                openedByTap = focused
                                            }
                                        },
                                    )
                                }
                            } catch (end: ScreenEndedException) {
                                stopped = when (end.reason) {
                                    ScreenEnd.DisconnectedOnLaptop -> "Viewing was stopped on the laptop."
                                    ScreenEnd.CaptureFailed -> "The laptop can't show its screen."
                                }
                                break
                            } catch (_: IOException) {
                                if (++failures > 5) {
                                    stopped = "The laptop can't be reached."
                                    break
                                }
                            } finally {
                                socket = null
                            }
                            delay(1_000L * failures)
                        }
                    }
                }
            }
            when (val reason = stopped) {
                null -> if (socket == null || view == null) CircularProgressIndicator(Modifier.align(Alignment.Center))
                else -> Column(
                    Modifier.align(Alignment.Center).padding(24.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(16.dp),
                ) {
                    Text(reason, textAlign = TextAlign.Center)
                    Button({ stopped = null }) { Text("Connect again") }
                }
            }
        }

        if (keyboard) {
            AndroidView(
                ::KeyboardView,
                Modifier.size(1.dp),
                update = {
                    it.onText = ::type
                    it.onKey = ::press
                    it.onKeys = { keys -> send(ToHub.Keys(keys)) }
                },
                onRelease = KeyboardView::hide,
            )
        }
        val switches = @Composable { modifier: Modifier ->
            Switch("Touchpad", touchpad, modifier) { touchpad = !touchpad }
            Switch("Keyboard", keyboard, modifier) {
                keyboard = !keyboard
                openedByTap = false
            }
        }
        Column(Modifier.background(MaterialTheme.colorScheme.surfaceContainerLow).padding(8.dp)) {
            if (!low) {
                Row(Modifier.padding(bottom = 8.dp), Arrangement.spacedBy(8.dp)) { switches(Modifier.weight(1f)) }
            }
            // Backspace and Enter always stay in reach.
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(
                    Modifier.weight(1f).horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    if (low) {
                        IconButton(onBack) { AppIcon(R.drawable.ic_back, "Back") }
                        switches(Modifier)
                    }
                    FIRST_KEYS.forEach { (key, label) -> KeyButton(label) { press(key) } }
                    MODIFIERS.forEach { (key, label) ->
                        KeyButton(label, held = key in held) { held = if (key in held) held - key else held + key }
                    }
                    MORE_KEYS.forEach { (key, label) -> KeyButton(label) { press(key) } }
                    if (low) menus()
                }
                KeyButton("⌫", description = "Backspace") { press("backspace") }
                KeyButton("Enter", Modifier.width(76.dp), held = true) { press("enter") }
            }
        }
    }
}

@Composable
private fun Switch(label: String, on: Boolean, modifier: Modifier, onClick: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Button(
        onClick,
        modifier.height(46.dp).semantics { selected = on },
        colors = ButtonDefaults.buttonColors(
            if (on) colors.primaryContainer else colors.surfaceContainer,
            if (on) colors.onPrimaryContainer else colors.onSurface,
        ),
    ) { Text(label) }
}

/** Laptops name their own display after the kind of cable inside. */
internal fun monitorLabel(name: String?): String = when {
    name == null -> "All screens"
    listOf("eDP", "LVDS", "DSI").any { name.startsWith(it) } -> "Laptop screen"
    else -> name
}

/** A key like on a keyboard. [held] fills it with colour. */
@Composable
internal fun KeyButton(
    label: String,
    modifier: Modifier = Modifier,
    held: Boolean = false,
    description: String? = null,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    Button(
        onClick,
        modifier.height(46.dp).widthIn(min = 44.dp).semantics { description?.let { contentDescription = it } },
        enabled,
        shape = RoundedCornerShape(12.dp),
        colors = ButtonDefaults.buttonColors(
            if (held) colors.primary else colors.surfaceContainerHigh,
            if (held) colors.onPrimary else colors.onSurface,
        ),
        contentPadding = PaddingValues(horizontal = 10.dp),
    ) { Text(label, maxLines = 1) }
}

@Composable
private fun Menu(label: String, items: List<String>, onPick: (Int) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        TextButton({ open = true }) { Text(label) }
        DropdownMenu(open, onDismissRequest = { open = false }) {
            items.forEachIndexed { index, item ->
                DropdownMenuItem({ Text(item) }, onClick = {
                    open = false
                    onPick(index)
                })
            }
        }
    }
}

/** Hides the system bars and keeps the display on while the laptop is shown. */
@Composable
private fun FullScreen() {
    val activity = LocalActivity.current ?: return
    DisposableEffect(activity) {
        val window = activity.window
        val bars = WindowCompat.getInsetsController(window, window.decorView)
        bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        bars.hide(WindowInsetsCompat.Type.systemBars())
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        onDispose {
            bars.show(WindowInsetsCompat.Type.systemBars())
            window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
    }
}
