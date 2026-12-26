package dev.oxideck.app

import dev.oxideck.app.link.Pane
import dev.oxideck.app.link.Project
import dev.oxideck.app.link.Tab
import dev.oxideck.app.ui.numbered
import org.junit.Assert.assertEquals
import org.junit.Test

class ProjectNamesTest {
    @Test
    fun onlyTerminalsWithTheSameNameGetNumbers() {
        val tabs = listOf(
            Tab(1, "work", listOf(Pane(1, ""), Pane(2, ""))),
            Tab(2, "server", listOf(Pane(3, ""))),
            Tab(3, "work", listOf(Pane(4, ""))),
        )

        val names = numbered(Project(1, "shop-app", null, 0, tabs)).map { it.first }

        assertEquals(listOf("work 1", "work 2", "server", "work 3"), names)
    }
}
