package dev.oxideck.app

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.TouchInjectionScope
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performTouchInput
import dev.oxideck.app.link.MouseButton.Left
import dev.oxideck.app.link.MouseButton.Right
import dev.oxideck.app.link.ToHub
import dev.oxideck.app.link.ToHub.Button
import dev.oxideck.app.link.ToHub.MoveTo
import dev.oxideck.app.link.ToHub.Scroll
import dev.oxideck.app.screen.View
import dev.oxideck.app.screen.controlLaptop
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

class GesturesTest {
    @get:Rule
    val compose = createComposeRule()

    private val sent = mutableListOf<ToHub>()

    // The picture is exactly as large as the space, so 100 pixels are a tenth of the laptop.
    private var view = View(space = Size(1000f, 1000f), picture = Size(1000f, 1000f))
    private var pointer = Offset(0.5f, 0.5f)

    private fun touch(touchpad: Boolean, block: TouchInjectionScope.() -> Unit) {
        compose.setContent {
            val side = with(LocalDensity.current) { 1000.toDp() }
            Box(
                Modifier.testTag("screen").requiredSize(side).pointerInput(Unit) {
                    controlLaptop(
                        touchpad = touchpad,
                        view = { view },
                        onView = { view = it },
                        pointer = { pointer },
                        onPointer = {
                            pointer = it
                            sent += MoveTo(it.x, it.y)
                        },
                        send = { sent += it },
                    )
                },
            )
        }
        compose.onNodeWithTag("screen").performTouchInput(block)
        compose.waitForIdle()
    }

    private fun click(button: dev.oxideck.app.link.MouseButton) =
        listOf(Button(button, down = true), Button(button, down = false))

    @Test
    fun tapClicksWhereTheFingerIs() {
        touch(touchpad = false) { click(Offset(200f, 700f)) }

        assertEquals(listOf(MoveTo(0.2f, 0.7f)) + click(Left), sent)
    }

    @Test
    fun holdingIsARightClick() {
        touch(touchpad = false) { longClick(Offset(200f, 700f)) }

        assertEquals(listOf(MoveTo(0.2f, 0.7f)) + click(Right), sent)
    }

    @Test
    fun slidingDragsFromWhereItStarted() {
        touch(touchpad = false) {
            down(Offset(200f, 200f))
            moveTo(Offset(400f, 200f))
            moveTo(Offset(500f, 300f))
            up()
        }

        assertEquals(
            listOf(
                MoveTo(0.2f, 0.2f),
                Button(Left, down = true),
                MoveTo(0.4f, 0.2f),
                MoveTo(0.5f, 0.3f),
                Button(Left, down = false),
            ),
            sent,
        )
    }

    @Test
    fun twoFingerTapIsARightClick() {
        touch(touchpad = true) {
            down(0, Offset(400f, 400f))
            down(1, Offset(600f, 400f))
            up(0)
            up(1)
        }

        assertEquals(click(Right), sent)
    }

    @Test
    fun slidingTwoFingersUpScrollsDown() {
        touch(touchpad = false) {
            down(0, Offset(400f, 800f))
            down(1, Offset(600f, 800f))
            repeat(10) {
                updatePointerBy(0, Offset(0f, -50f))
                updatePointerBy(1, Offset(0f, -50f))
                move()
            }
            up(0)
            up(1)
        }

        val steps = sent.filterIsInstance<Scroll>()
        assertTrue("$sent", steps.sumOf { it.y } > 0 && steps.all { it.y >= 0 && it.x == 0 })
        assertTrue("$sent", sent.none { it is Button })
        assertEquals(1f, view.zoom)
    }

    @Test
    fun pinchingZoomsWithoutTouchingTheLaptop() {
        touch(touchpad = false) {
            down(0, Offset(450f, 500f))
            down(1, Offset(550f, 500f))
            repeat(10) {
                updatePointerBy(0, Offset(-20f, 0f))
                updatePointerBy(1, Offset(20f, 0f))
                move()
            }
            up(0)
            up(1)
        }

        assertTrue("zoom ${view.zoom}", view.zoom > 2f)
        assertEquals(emptyList<ToHub>(), sent)
    }

    @Test
    fun pinchingWithOneFingerHeldStillZooms() {
        touch(touchpad = false) {
            down(0, Offset(400f, 500f))
            down(1, Offset(500f, 500f))
            repeat(10) {
                updatePointerBy(1, Offset(20f, 6f))
                move()
            }
            up(0)
            up(1)
        }

        assertTrue("zoom ${view.zoom}", view.zoom > 2f)
        assertEquals(emptyList<ToHub>(), sent)
    }

    @Test
    fun pinchingInZoomsOut() {
        view = view.zoomed(4f, Offset(500f, 500f), Offset.Zero)
        touch(touchpad = false) {
            down(0, Offset(200f, 500f))
            down(1, Offset(800f, 500f))
            repeat(10) {
                updatePointerBy(0, Offset(22f, 0f))
                updatePointerBy(1, Offset(-22f, 0f))
                move()
            }
            up(0)
            up(1)
        }

        assertTrue("zoom ${view.zoom}", view.zoom < 2f)
        assertEquals(emptyList<ToHub>(), sent)
    }

    @Test
    fun anUnsteadyTwoFingerTapIsStillARightClick() {
        touch(touchpad = true) {
            down(0, Offset(400f, 400f))
            down(1, Offset(600f, 400f))
            updatePointerBy(1, Offset(-2f, 1f))
            move()
            up(0)
            up(1)
        }

        assertEquals(click(Right), sent)
    }

    @Test
    fun aPinchThatStartsAsASlideStillZooms() {
        touch(touchpad = false) {
            down(0, Offset(400f, 500f))
            down(1, Offset(500f, 500f))
            repeat(3) {
                updatePointerBy(0, Offset(0f, 15f))
                updatePointerBy(1, Offset(0f, 15f))
                move()
            }
            repeat(10) {
                updatePointerBy(0, Offset(-20f, 0f))
                updatePointerBy(1, Offset(20f, 0f))
                move()
            }
            up(0)
            up(1)
        }

        assertTrue("zoom ${view.zoom}", view.zoom > 2f)
    }

    @Test
    fun slidingTwoFingersMovesAZoomedPictureBeforeItScrolls() {
        view = view.zoomed(2f, Offset(500f, 500f), Offset.Zero)
        touch(touchpad = false) {
            down(0, Offset(400f, 500f))
            down(1, Offset(600f, 500f))
            repeat(4) {
                updatePointerBy(0, Offset(0f, -50f))
                updatePointerBy(1, Offset(0f, -50f))
                move()
            }
        }

        assertEquals(-500f, view.area.left, 1f)
        assertTrue("${view.area.top}", view.area.top < -600f)
        assertEquals(emptyList<ToHub>(), sent)
    }

    @Test
    fun slidingFurtherThanTheEdgeOfAZoomedPictureScrolls() {
        view = view.zoomed(2f, Offset(500f, 1000f), Offset.Zero)
        touch(touchpad = false) {
            down(0, Offset(400f, 800f))
            down(1, Offset(600f, 800f))
            repeat(10) {
                updatePointerBy(0, Offset(0f, -50f))
                updatePointerBy(1, Offset(0f, -50f))
                move()
            }
            up(0)
            up(1)
        }

        assertEquals(-1000f, view.area.top, 1f)
        assertTrue("$sent", sent.filterIsInstance<Scroll>().sumOf { it.y } > 0)
    }

    @Test
    fun touchpadModeAlwaysScrollsBecauseThePictureFollowsThePointer() {
        view = view.zoomed(2f, Offset(500f, 500f), Offset.Zero)
        val before = view
        touch(touchpad = true) {
            down(0, Offset(400f, 800f))
            down(1, Offset(600f, 800f))
            repeat(10) {
                updatePointerBy(0, Offset(0f, -50f))
                updatePointerBy(1, Offset(0f, -50f))
                move()
            }
            up(0)
            up(1)
        }

        assertEquals(before, view)
        assertTrue("$sent", sent.filterIsInstance<Scroll>().sumOf { it.y } > 0)
    }

    @Test
    fun touchpadMovesThePointerAndTapsWhereItIs() {
        touch(touchpad = true) {
            down(Offset(100f, 100f))
            moveTo(Offset(200f, 100f))
            up()
            advanceEventTime(1_000)
            click(Offset(900f, 900f))
        }

        assertTrue("${pointer.x}", pointer.x in 0.6f..0.7f)
        assertEquals(0.5f, pointer.y)
        assertEquals(click(Left), sent.takeLast(2))
        assertEquals(2, sent.count { it is Button })
    }

    @Test
    fun touchpadDragsAfterATap() {
        touch(touchpad = true) {
            click(Offset(500f, 500f))
            advanceEventTime(100)
            down(Offset(500f, 500f))
            moveTo(Offset(600f, 500f))
            up()
        }

        val buttons = sent.filterIsInstance<Button>()
        assertEquals(click(Left) + click(Left), buttons)
        assertTrue("$sent", sent.indexOfLast { it is MoveTo } > sent.indexOf(buttons[2]))
    }
}
