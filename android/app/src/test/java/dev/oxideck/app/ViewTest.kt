package dev.oxideck.app

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import dev.oxideck.app.files.safeName
import dev.oxideck.app.screen.View
import org.junit.Assert.assertEquals
import org.junit.Test

class ViewTest {
    private val view = View(space = Size(1000f, 1000f), picture = Size(1920f, 1080f))

    private fun assertNear(expected: Offset, actual: Offset) {
        assertEquals(expected.x, actual.x, 0.01f)
        assertEquals(expected.y, actual.y, 0.01f)
    }

    @Test
    fun fitsAndCentresTheWholePicture() {
        assertNear(Offset(0f, 218.75f), view.area.topLeft)
        assertNear(Offset(1000f, 781.25f), view.area.bottomRight)
        assertNear(Offset(0.5f, 0.5f), view.toLaptop(Offset(500f, 500f)))
    }

    @Test
    fun touchesOutsideThePictureLandOnItsEdge() {
        assertNear(Offset(0f, 1f), view.toLaptop(Offset(-5f, 990f)))
    }

    @Test
    fun zoomKeepsTheSpotUnderTheFingers() {
        val fingers = Offset(300f, 400f)
        val before = view.toLaptop(fingers)

        val zoomed = view.zoomed(3f, fingers, Offset.Zero)

        assertNear(before, zoomed.toLaptop(fingers))
        assertEquals(3f, zoomed.zoom)
    }

    @Test
    fun zoomStaysBetweenWholePictureAndMaximum() {
        assertEquals(1f, view.zoomed(0.1f, Offset(1f, 1f), Offset.Zero).zoom)
        assertEquals(6f, view.zoomed(100f, Offset(1f, 1f), Offset.Zero).zoom)
    }

    @Test
    fun thePictureCanNotBeMovedOffTheScreen() {
        val moved = view.zoomed(4f, Offset(500f, 500f), Offset(99_999f, 99_999f))

        assertNear(Offset.Zero, moved.area.topLeft)
    }

    @Test
    fun aZoomedPictureCanBeMovedUpToItsEdge() {
        val zoomed = View(Size(1000f, 1000f), Size(1000f, 1000f)).zoomed(2f, Offset(500f, 500f), Offset.Zero)

        assertNear(Offset(-400f, -600f), zoomed.moved(Offset(100f, -100f)).area.topLeft)
        assertNear(Offset(0f, -1000f), zoomed.moved(Offset(900f, -900f)).area.topLeft)
        assertEquals(view.area, view.moved(Offset(50f, 50f)).area)
    }

    @Test
    fun theKeyboardDoesNotShrinkThePictureAndKeepsThePointerInSight() {
        val wide = View(space = Size(1920f, 1080f), picture = Size(1920f, 1080f))
        val pointer = Offset(0.5f, 0.9f)

        val opened = wide.withSpace(Size(1920f, 400f), pointer, margin = 50f)
        assertEquals(1920f, opened.area.width, 0.5f)
        assertEquals(350f, opened.fromLaptop(pointer).y, 0.5f)

        val closed = opened.withSpace(Size(1920f, 1080f), pointer, margin = 50f)
        assertEquals(wide, closed)
    }

    @Test
    fun turningTheDeviceShowsTheWholePictureAgain() {
        val turned = view.withSpace(Size(500f, 1000f), Offset(0.5f, 0.5f), margin = 50f)

        assertEquals(500f, turned.area.width, 0.5f)
    }

    @Test
    fun followsThePointerWhenItLeavesTheVisiblePart() {
        val zoomed = view.zoomed(4f, Offset(0f, 500f), Offset.Zero)

        val at = zoomed.showing(Offset(0.9f, 0.5f), margin = 50f).fromLaptop(Offset(0.9f, 0.5f))

        assertEquals(950f, at.x, 0.5f)
    }

    @Test
    fun namesFromOtherAppsBecomeSafe() {
        assertEquals("passwd", safeName("../../etc/passwd"))
        assertEquals("bashrc", safeName(".bashrc"))
        assertEquals("file", safeName(null))
        assertEquals("photo 1.jpg", safeName("photo 1.jpg"))
    }
}
