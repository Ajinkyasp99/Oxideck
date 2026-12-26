package dev.oxideck.app

import dev.oxideck.app.ui.fitForPhone
import org.junit.Assert.assertEquals
import org.junit.Test

class SessionTextTest {
    @Test
    fun longLinesAndEmptyRowsAreShortened() {
        val wide = "Answer\n\n   \n\n\n" + "─".repeat(110) + "\n❯ next"

        assertEquals("Answer\n\n" + "─".repeat(24) + "\n❯ next", fitForPhone(wide))
    }

    @Test
    fun normalTextStaysAsItIs() {
        val text = "fn main() {\n    a();\n\n    b(); // -- done\n}"

        assertEquals(text, fitForPhone(text))
    }
}
