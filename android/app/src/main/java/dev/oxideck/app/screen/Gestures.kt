package dev.oxideck.app.screen

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculateCentroidSize
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerEvent
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.unit.dp
import dev.oxideck.app.link.MouseButton
import dev.oxideck.app.link.ToHub
import kotlin.math.abs

/** Finger movement for one mouse wheel step. */
private val SCROLL_STEP = 24.dp

/** How much faster the pointer moves than the finger in touchpad mode. */
private const val POINTER_SPEED = 1.4f

/** Time to put the finger down again after a tap to start dragging in touchpad mode. */
private const val DRAG_AFTER_TAP_MS = 250L

private enum class TwoFingers { Undecided, Scroll, Zoom }

/**
 * Turns fingers into mouse actions.
 *
 * Touch mode: tap to click, hold for a right click, slide to drag.
 * Touchpad mode: slide to move the pointer, tap to click, tap and slide to drag.
 * Both: tap with two fingers for a right click, slide two fingers to scroll, pinch to zoom.
 */
suspend fun PointerInputScope.controlLaptop(
    touchpad: Boolean,
    view: () -> View?,
    onView: (View) -> Unit,
    pointer: () -> Offset,
    onPointer: (Offset) -> Unit,
    send: (ToHub) -> Unit,
) {
    val slop = viewConfiguration.touchSlop
    val scrollStep = SCROLL_STEP.toPx()
    var lastTapEnd = -DRAG_AFTER_TAP_MS

    fun click(button: MouseButton) {
        send(ToHub.Button(button, down = true))
        send(ToHub.Button(button, down = false))
    }

    fun pointAt(finger: Offset) {
        if (!touchpad) view()?.let { onPointer(it.toLaptop(finger)) }
    }

    awaitEachGesture {
        val first = awaitFirstDown()
        val start = first.position
        val startTime = first.uptimeMillis
        val dragsAfterTap = touchpad && startTime - lastTapEnd < DRAG_AFTER_TAP_MS
        var moved = false
        var dragging = false
        var held = false
        var mostFingers = 1
        var twoFingers = TwoFingers.Undecided
        var pinchStart = 0f
        var slideStart = Offset.Zero
        var scrollRest = Offset.Zero
        var now = startTime

        try {
            while (true) {
                val mayBecomeHold = !touchpad && !moved && !held && mostFingers == 1
                val event: PointerEvent? = if (mayBecomeHold) {
                    val left = viewConfiguration.longPressTimeoutMillis - (now - startTime)
                    withTimeoutOrNull(left.coerceAtLeast(1)) { awaitPointerEvent() }
                } else {
                    awaitPointerEvent()
                }
                if (event == null) {
                    held = true
                    pointAt(start)
                    click(MouseButton.Right)
                    continue
                }
                now = event.changes.maxOf { it.uptimeMillis }
                val fingers = event.changes.filter { it.pressed }
                if (fingers.isEmpty()) break
                if (fingers.size >= 2) {
                    val center = event.calculateCentroid()
                    val spread = event.calculateCentroidSize()
                    if (mostFingers == 1 || event.changes.any { it.pressed != it.previousPressed }) {
                        mostFingers = maxOf(mostFingers, fingers.size)
                        pinchStart = spread
                        slideStart = center
                        if (dragging) {
                            send(ToHub.Button(MouseButton.Left, down = false))
                            dragging = false
                        }
                    }
                    if (center == Offset.Unspecified) continue
                    if (twoFingers == TwoFingers.Undecided) {
                        val pinch = abs(spread - pinchStart)
                        val slide = (center - slideStart).getDistance()
                        if (pinch > slop && pinch > slide) {
                            twoFingers = TwoFingers.Zoom
                        } else if (slide > slop) {
                            twoFingers = TwoFingers.Scroll
                            pointAt(start)
                        }
                    }
                    when (twoFingers) {
                        TwoFingers.Undecided -> Unit
                        TwoFingers.Zoom -> view()?.let {
                            val previous = event.calculateCentroid(useCurrent = false)
                            onView(it.zoomed(event.calculateZoom(), previous, event.calculatePan()))
                        }
                        TwoFingers.Scroll -> {
                            // The page follows the fingers, so the wheel turns the other way.
                            scrollRest -= event.calculatePan() / scrollStep
                            val (x, y) = scrollRest.x.toInt() to scrollRest.y.toInt()
                            if (x != 0 || y != 0) {
                                send(ToHub.Scroll(x, y))
                                scrollRest -= Offset(x.toFloat(), y.toFloat())
                            }
                        }
                    }
                } else if (mostFingers == 1 && !held) {
                    val finger = fingers.single()
                    if (!moved && (finger.position - start).getDistance() > slop) {
                        moved = true
                        pointAt(start)
                        if (!touchpad || dragsAfterTap) {
                            send(ToHub.Button(MouseButton.Left, down = true))
                            dragging = true
                        }
                    }
                    if (moved && touchpad) {
                        view()?.area?.let {
                            val step = (finger.position - finger.previousPosition) * POINTER_SPEED
                            val at = pointer() + Offset(step.x / it.width, step.y / it.height)
                            onPointer(Offset(at.x.coerceIn(0f, 1f), at.y.coerceIn(0f, 1f)))
                        }
                    } else if (moved) {
                        pointAt(finger.position)
                    }
                }
                event.changes.forEach { it.consume() }
            }
        } finally {
            if (dragging) send(ToHub.Button(MouseButton.Left, down = false))
        }

        val quick = now - startTime < viewConfiguration.longPressTimeoutMillis
        if (mostFingers == 2 && twoFingers == TwoFingers.Undecided && quick) {
            pointAt(start)
            click(MouseButton.Right)
        } else if (mostFingers == 1 && !moved && !held) {
            pointAt(start)
            click(MouseButton.Left)
            lastTapEnd = now
        }
    }
}
