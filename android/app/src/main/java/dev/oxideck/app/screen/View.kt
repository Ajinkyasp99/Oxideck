package dev.oxideck.app.screen

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import kotlin.math.min

/** Which part of the laptop picture is on screen, and how large. */
data class View(
    /** The space the picture may use, in pixels. */
    val space: Size,
    val picture: Size,
    val zoom: Float = 1f,
    /** How far the top left corner of the space is moved, in pixels. */
    val shift: Offset = Offset.Zero,
) {
    private val fit get() = min(space.width / picture.width, space.height / picture.height)

    /** Where the whole picture is drawn. Parts of it can be outside the space. */
    val area: Rect
        get() {
            val size = picture * (fit * zoom)
            // Centred while it is smaller than the space, otherwise it can be moved around.
            fun place(space: Float, size: Float, shift: Float) =
                if (size <= space) (space - size) / 2 else shift.coerceIn(space - size, 0f)
            return Rect(
                Offset(place(space.width, size.width, shift.x), place(space.height, size.height, shift.y)),
                size,
            )
        }

    /** From a finger to a place on the laptop screen, 0 to 1. */
    fun toLaptop(finger: Offset): Offset = area.let {
        Offset(
            ((finger.x - it.left) / it.width).coerceIn(0f, 1f),
            ((finger.y - it.top) / it.height).coerceIn(0f, 1f),
        )
    }

    fun fromLaptop(place: Offset): Offset = area.let {
        Offset(it.left + place.x * it.width, it.top + place.y * it.height)
    }

    /** Zooms while the spot under the fingers stays under them, and follows their movement. */
    fun zoomed(factor: Float, center: Offset, move: Offset): View {
        val under = toLaptop(center)
        val new = copy(zoom = (zoom * factor).coerceIn(1f, MAX_ZOOM))
        val size = new.area.size
        val shift = center + move - Offset(under.x * size.width, under.y * size.height)
        return new.copy(shift = shift).settled()
    }

    /** Moves the picture, but not further than its edges. */
    fun moved(by: Offset): View = copy(shift = area.topLeft + by).settled()

    /** When the keyboard opens or closes, the picture keeps its size and shows the [pointer]. */
    fun withSpace(new: Size, pointer: Offset, margin: Float): View {
        val resized = copy(space = new)
        if (new.width != space.width) return resized
        return resized.copy(zoom = (zoom * fit / resized.fit).coerceIn(1f, MAX_ZOOM)).showing(pointer, margin)
    }

    /** Moves the picture just enough to bring a place into view. */
    fun showing(place: Offset, margin: Float): View {
        val at = fromLaptop(place)
        fun fix(at: Float, space: Float) = when {
            at < margin -> margin - at
            at > space - margin -> space - margin - at
            else -> 0f
        }
        return copy(shift = area.topLeft + Offset(fix(at.x, space.width), fix(at.y, space.height))).settled()
    }

    private fun settled() = copy(shift = area.topLeft)

    private companion object {
        const val MAX_ZOOM = 6f
    }
}
