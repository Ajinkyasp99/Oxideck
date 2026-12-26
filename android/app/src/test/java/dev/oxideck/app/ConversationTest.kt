package dev.oxideck.app

import dev.oxideck.app.ui.Block
import dev.oxideck.app.ui.Entry
import dev.oxideck.app.ui.Step
import dev.oxideck.app.ui.markdownBlocks
import dev.oxideck.app.ui.readConversation
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

private val RULE = "─".repeat(60)
private val PROMPT = "\n$RULE\n❯ \n$RULE\n\n  ⏵⏵ auto mode on (shift+tab to cycle) · ← 3 agents"

class ConversationTest {
    @Test
    fun messagesToolsAndTheStatusLineAreToldApart() {
        val read = readConversation(
            """
            |❯ fix the login bug
            |  and the tests
            |
            |● I'll look at it first.
            |
            |  Ran 2 shell commands
            |
            |● Bash(cargo test)
            |  ⎿  running 3 tests
            |     ok
            |
            |● It works now. · summary
            |
            |✻ Baked for 56s · done 3:41 PM
            """.trimMargin() + PROMPT,
        )

        assertTrue(read.isAgent)
        assertNull(read.busy)
        assertEquals("auto mode on", read.mode)
        assertEquals(
            listOf(
                Entry.You("fix the login bug\nand the tests"),
                Entry.Says(listOf(Block.Paragraph("I'll look at it first."))),
                Entry.Did(
                    listOf(Step("Ran 2 shell commands", ""), Step("Bash(cargo test)", "running 3 tests\nok")),
                ),
                Entry.Says(listOf(Block.Paragraph("It works now."))),
                Entry.Note("Baked for 56s · done 3:41 PM"),
            ),
            read.entries,
        )
    }

    @Test
    fun wrappedLinesAreJoinedButCodeKeepsItsLines() {
        val read = readConversation(
            """
            |● The first line of this answer goes up to the very edge of
            |  the terminal.
            |
            |  What changed
            |
            |  - One item that is also so long that it does not fit into
            |    a single line
            |  - Two
            |
            |  git add README.md
            |  git push
            """.trimMargin() + PROMPT,
        )

        assertEquals(
            listOf(
                Entry.Says(
                    listOf(
                        Block.Paragraph("The first line of this answer goes up to the very edge of the terminal."),
                        Block.Heading("What changed"),
                        Block.Item("•", "One item that is also so long that it does not fit into a single line", 0),
                        Block.Item("•", "Two", 0),
                        Block.Code("git add README.md\ngit push"),
                    ),
                ),
            ),
            read.entries,
        )
    }

    @Test
    fun aNumberedTitleIsNotAList() {
        val read = readConversation("● 1. Turn on Pages\n\n  Go to Settings.\n\n  1. One\n  2. Two\n$PROMPT")

        assertEquals(
            listOf(
                Block.Heading("1. Turn on Pages"),
                Block.Paragraph("Go to Settings."),
                Block.Item("1.", "One", 0),
                Block.Item("2.", "Two", 0),
            ),
            (read.entries.single() as Entry.Says).blocks,
        )
    }

    @Test
    fun outputStaysTogetherAndIsFoldedEvenIfItsStartIsGone() {
        val read = readConversation(
            """
            |     12 + fn a() {}
            |
            |     14 + fn b() {}
            |  ⎿  Updated b.rs
            |
            |● Bash(cat notes)
            |  ⎿  one
            |
            |     two
            |
            |  Both are done now.
            """.trimMargin() + PROMPT,
        )

        assertEquals(
            listOf(
                listOf("Earlier output", "Bash(cat notes)"),
                listOf(Block.Paragraph("Both are done now.")),
            ),
            read.entries.map { entry ->
                if (entry is Entry.Did) entry.steps.map { it.title } else (entry as Entry.Says).blocks
            },
        )
        assertEquals("one\n\ntwo", (read.entries.first() as Entry.Did).steps.last().output)
    }

    @Test
    fun aMessageThatStartsLikeAToolIsStillAMessage() {
        val messages = listOf("All 23 tests, unit tests and lint pass.", "Updated 3 files, and all of them work.")

        val read = readConversation(messages.joinToString("\n\n") { "● $it" } + "\n" + PROMPT)

        assertEquals(messages.map { Entry.Says(listOf(Block.Paragraph(it))) }, read.entries)
    }

    @Test
    fun aTableGetsItsCellsBack() {
        val read = readConversation(
            """
            |● Results:
            |
            |  ┌─────────┬──────────────┐
            |  │ Part    │ State        │
            |  ├─────────┼──────────────┤
            |  │ Hub     │ all tests    │
            |  │         │ pass         │
            |  ├─────────┼──────────────┤
            |  │ Android │ builds       │
            |  └─────────┴──────────────┘
            """.trimMargin() + PROMPT,
        )

        assertEquals(
            Block.Table(listOf(listOf("Part", "State"), listOf("Hub", "all tests pass"), listOf("Android", "builds"))),
            (read.entries.single() as Entry.Says).blocks.last(),
        )
    }

    @Test
    fun whatTheAgentIsDoingNowIsNotAMessage() {
        val read = readConversation(
            "❯ go\n\n✶ Considering… (12s · ↓ 1.4k tokens)\n  ⎿  Tip: Use /permissions\n$PROMPT",
        )

        assertEquals("Considering… 12s · ↓ 1.4k tokens", read.busy)
        assertEquals(listOf(Entry.You("go")), read.entries)
    }

    @Test
    fun aQuestionShowsItsOptions() {
        val read = readConversation(
            """
            |❯ clean up
            |
            |● Bash(rm -r build)
            |
            |$RULE
            | Bash command
            |
            |   rm -r build
            |
            | Do you want to proceed?
            | ❯ 1. Yes
            |   2. Yes, and don't ask again
            |      for this folder
            |   3. No
            |
            | Esc to cancel
            """.trimMargin(),
        )

        val menu = read.menu!!
        assertTrue(read.isAgent)
        assertEquals("Bash command\n\n  rm -r build\n\nDo you want to proceed?", menu.question)
        assertEquals(listOf("Yes", "Yes, and don't ask again for this folder", "No"), menu.options)
        assertEquals(0, menu.selected)
        assertEquals(2, read.entries.size)
    }

    @Test
    fun optionsThatNeedMoreThanOneKeyAreLeftToTheTerminal() {
        val read = readConversation("● Hm.\n\n$RULE\nWhich ones?\n❯ 1. [ ] One\n  2. [✔] Two\n\nSpace to select")

        assertEquals(emptyList<String>(), read.menu!!.options)
        assertTrue("Two" in read.menu.question)
    }

    @Test
    fun codexIsReadTheSameWay() {
        val read = readConversation(
            """
            |› add a test
            |
            |• Explored
            |  └ Read main.rs
            |
            |• Ran cargo test
            |  └ ok
            |
            |• Done, it passes.
            |
            |─ Worked for 1m 02s ${"─".repeat(40)}
            |
            |• Working (3s • esc to interrupt)
            |
            |$RULE
            |› Ask Codex to do anything
            |$RULE
            |  ? for shortcuts
            """.trimMargin(),
        )

        assertEquals("Working 3s", read.busy)
        assertEquals(
            listOf(
                Entry.You("add a test"),
                Entry.Did(listOf(Step("Explored", "Read main.rs"), Step("Ran cargo test", "ok"))),
                Entry.Says(listOf(Block.Paragraph("Done, it passes."))),
                Entry.Note("Worked for 1m 02s"),
            ),
            read.entries,
        )
    }

    @Test
    fun aShellIsNotAnAgent() {
        assertFalse(readConversation("me@laptop:~$ ls\nCargo.toml  src\nme@laptop:~$").isAgent)
        assertFalse(readConversation("").isAgent)
    }

    @Test
    fun theWelcomeBoxAndTheShellBeforeItAreLeftOut() {
        val read = readConversation("me@laptop:~$ claude\n╭────────╮\n│ Hello  │\n╰────────╯\n\n❯ hi\n\n● Hello!\n$PROMPT")

        assertEquals(2, read.entries.size)
        assertEquals(Entry.You("hi"), read.entries.first())
    }

    @Test
    fun markdownFromAHookIsReadToo() {
        assertEquals(
            listOf(
                Block.Paragraph("**Ready.** See `a.rs`."),
                Block.Heading("Next"),
                Block.Item("1.", "Push", 0),
                Block.Item("•", "deeper", 1),
                Block.Code("a\n\nb"),
                Block.Table(listOf(listOf("A", "B"), listOf("1", "2"))),
            ),
            markdownBlocks("**Ready.** See `a.rs`.\n\n### Next\n1. Push\n   - deeper\n\n```sh\na\n\nb\n```\n| A | B |\n|---|---|\n| 1 | 2 |"),
        )
    }
}
