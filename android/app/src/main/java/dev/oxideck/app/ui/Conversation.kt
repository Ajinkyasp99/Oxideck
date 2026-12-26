package dev.oxideck.app.ui

/**
 * A conversation with Claude Code or Codex, read from the text of its terminal. Agents only tell us what
 * they draw there, so anything that isn't recognised stays visible as normal text.
 */
data class Conversation(
    val entries: List<Entry>,
    /** What the agent is doing right now. */
    val busy: String? = null,
    /** A question that is answered by picking an option. */
    val menu: Menu? = null,
    /** How much the agent may do by itself, such as "plan mode on". */
    val mode: String? = null,
    /** False for a shell or any other program. */
    val isAgent: Boolean = false,
)

sealed interface Entry {
    data class You(val text: String) : Entry
    data class Says(val blocks: List<Block>) : Entry
    data class Did(val steps: List<Step>) : Entry
    data class Note(val text: String) : Entry
}

/** A command, an edit or another tool, with what came out of it. */
data class Step(val title: String, val output: String)

/** [options] is empty if it needs more than picking one of them. */
data class Menu(val question: String, val options: List<String>, val selected: Int)

sealed interface Block {
    data class Paragraph(val text: String) : Block
    data class Heading(val text: String) : Block
    data class Item(val marker: String, val text: String, val depth: Int) : Block
    data class Code(val text: String) : Block
    /** The first row is the header. */
    data class Table(val rows: List<List<String>>) : Block
}

fun readConversation(text: String): Conversation {
    val lines = text.lines().map { it.trimEnd() }.dropLastWhile { it.isEmpty() }
    val width = lines.maxOfOrNull { it.length } ?: 0
    val prompt = findPrompt(lines)
    val menu = if (prompt == null) findMenu(lines) else null
    var busy: String? = null
    val entries = mutableListOf<Entry>()

    fun add(entry: Entry) {
        val last = entries.lastOrNull()
        when {
            entry is Entry.Did && last is Entry.Did -> entries[entries.lastIndex] = Entry.Did(last.steps + entry.steps)
            entry is Entry.Says && entry.blocks.isEmpty() -> Unit
            else -> entries += entry
        }
    }

    val shown = withoutWelcome(lines.take(prompt ?: menu?.first ?: lines.size))
    for (part in split(shown)) {
        val first = part.first()
        val doing = BUSY.matchEntire(first)
        val worked = WORKED.matchEntire(first)
        when {
            doing != null -> busy = listOf(doing.groupValues[1], doing.groupValues[2]).filter { it.isNotEmpty() }
                .joinToString(" ").replace(INTERRUPT_HINT, "")
            worked != null -> {
                add(Entry.Note(worked.groupValues[1].trim()))
                says(part.drop(1), width).forEach(::add)
            }
            first.first() in YOU -> add(Entry.You(unindent(listOf("  " + first.drop(1).trim()) + part.drop(1)).joinToString("\n").trim()))
            else -> says(part, width).forEach(::add)
        }
    }
    val footer = if (prompt != null) lines.drop(prompt).joinToString("\n") else ""
    return Conversation(
        entries,
        busy.takeIf { menu == null },
        menu?.second,
        MODE.find(footer)?.value,
        isAgent = prompt != null || menu != null,
    )
}

/** Where the box for the next message starts. It is always the last thing on the screen. */
private fun findPrompt(lines: List<String>): Int? {
    val from = maxOf(0, lines.size - MAX_PROMPT)
    val end = (lines.lastIndex downTo from).firstOrNull { RULE.matches(lines[it]) }
    if (end != null) {
        val start = (end - 1 downTo from).firstOrNull { RULE.matches(lines[it]) || TITLED_RULE.matches(lines[it]) }
        if (start != null && lines.getOrNull(start + 1)?.firstOrNull() in YOU && !OPTION.containsMatchIn(lines[start + 1])) {
            return start
        }
    }
    // Some versions of Codex draw no lines around it.
    val last = (lines.lastIndex downTo from).firstOrNull { lines[it].isNotEmpty() && !lines[it][0].isWhitespace() }
    return last?.takeIf { lines[it].startsWith("›") && !OPTION.containsMatchIn(lines[it]) && CODEX_FOOTER.containsMatchIn(lines.last()) }
}

/** The line where a question starts, and the question. */
private fun findMenu(lines: List<String>): Pair<Int, Menu>? {
    val from = maxOf(0, lines.size - MAX_MENU)
    val picked = (lines.lastIndex downTo from).firstOrNull { PICKED.containsMatchIn(lines[it]) } ?: return null
    // An old message of the user can look the same, but then something else follows it.
    if (lines.drop(picked + 1).any { it.firstOrNull() in AGENT || BUSY.matches(it) }) return null

    val number = { line: String -> OPTION.find(line)?.groupValues?.get(1)?.toInt() }
    var first = picked
    for (i in picked downTo from) {
        if (number(lines[i]) == 1) {
            first = i
            break
        }
        if (RULE.matches(lines[i])) return null
    }
    if (number(lines[first]) != 1) return null

    val options = mutableListOf<String>()
    var selected = 0
    val column = OPTION.find(lines[first])!!.value.length
    for (i in first..lines.lastIndex) {
        val line = lines[i]
        val option = OPTION.find(line)
        when {
            option != null && option.groupValues[1].toInt() == options.size + 1 -> {
                if (i == picked) selected = options.size
                options += line.drop(option.value.length).trim()
            }
            line.isBlank() || RULE.matches(line) -> Unit
            line.takeWhile { it == ' ' }.length >= column - 1 && options.isNotEmpty() ->
                options[options.lastIndex] += " " + line.trim()
            else -> break
        }
    }
    if (options.size < 2) return null

    val start = (first - 1 downTo from).firstOrNull { RULE.matches(lines[it]) || lines[it].firstOrNull() in AGENT + YOU }
    val top = when {
        start == null -> from
        RULE.matches(lines[start]) -> start + 1
        // What the agent said or did before stays in the conversation.
        else -> (start until first).firstOrNull { lines[it].isEmpty() } ?: (start + 1)
    }
    val simple = options.none { CHECKBOX.containsMatchIn(it) }
    val question = unindent(lines.subList(top, if (simple) first else lines.size))
    return top to Menu(question.joinToString("\n").trim('\n'), if (simple) options else emptyList(), selected)
}

/** The box that agents show when they start, and what was in the terminal before it. */
private fun withoutWelcome(lines: List<String>): List<String> {
    val end = lines.indexOfLast { it.startsWith("╰") && it.endsWith("╯") }
    val logo = lines.indexOfLast { LOGO.containsMatchIn(it.take(12)) }
    return lines.drop(maxOf(end, logo) + 1)
}

/** One part for everything that starts at the left edge with a sign. */
private fun split(lines: List<String>): List<List<String>> {
    val parts = mutableListOf<MutableList<String>>()
    for (line in lines) {
        val starts = line.isNotEmpty() && (line[0] in AGENT || line[0] in YOU || BUSY.matches(line) || WORKED.matches(line))
        if (starts || parts.isEmpty()) {
            if (line.isNotEmpty()) parts += mutableListOf(line)
        } else {
            parts.last() += line
        }
    }
    return parts
}

/** What the agent said or did in one part. */
private fun says(part: List<String>, width: Int): List<Entry> {
    if (part.isEmpty()) return emptyList()
    val marked = part.first().firstOrNull() in AGENT
    val lines = unindent(if (marked) listOf(" " + part.first().drop(1)) + part.drop(1) else part)
    val entries = mutableListOf<Entry>()
    var text = mutableListOf<String>()
    fun finish() {
        if (text.isEmpty()) return
        entries += Entry.Says(blocks(text, width))
        text = mutableListOf()
    }

    val chunks = chunks(lines)
    // The text can start in the middle of what a command printed.
    val cut = if (marked) -1 else chunks.indexOfLast { chunk -> chunk.any(OUTPUT::containsMatchIn) }
    if (cut >= 0 && !(cut == 0 && chunks[0].indexOfFirst(OUTPUT::containsMatchIn) in 1..MAX_TITLE_LINES)) {
        entries += Entry.Did(listOf(Step("Earlier output", unindent(chunks.take(cut + 1).flatten()).joinToString("\n"))))
    }
    for ((index, chunk) in chunks.withIndex()) {
        val before = entries.lastOrNull() as? Entry.Did
        if (before != null && text.isEmpty()) {
            if (index <= cut) continue
            // What a command printed can have empty lines.
            val step = before.steps.last()
            if (step.output.isNotEmpty() && chunk.all { it.startsWith(OUTPUT_INDENT) }) {
                val more = chunk.joinToString("\n") { it.removePrefix(OUTPUT_INDENT) }
                entries[entries.lastIndex] = Entry.Did(before.steps.dropLast(1) + step.copy(output = "${step.output}\n\n$more"))
                continue
            }
        }
        val output = chunk.indexOfFirst { OUTPUT.containsMatchIn(it) }
        val title = chunk.first().trim()
        val isStep = output in 1..MAX_TITLE_LINES || (chunk.size == 1 && COUNTED.matches(title)) ||
            (marked && index == 0 && (CALL.matches(title) || CODEX_STEP.matches(title)))
        when {
            isStep -> {
                finish()
                val end = if (output in 1..MAX_TITLE_LINES) output else 1
                entries += Entry.Did(
                    listOf(
                        Step(
                            chunk.take(end).joinToString(" ") { it.trim() }.replace(EXPAND_HINT, ""),
                            unindent(chunk.drop(end).map { OUTPUT.replace(it) { sign -> " ".repeat(sign.value.length) } })
                                .joinToString("\n"),
                        ),
                    ),
                )
            }
            else -> {
                text += chunk
                text += ""
            }
        }
    }
    finish()
    return entries
}

private fun chunks(lines: List<String>): List<List<String>> {
    val chunks = mutableListOf(mutableListOf<String>())
    for (line in lines) {
        if (line.isNotBlank() && !RULE.matches(line.trim())) chunks.last() += line else if (chunks.last().isNotEmpty()) chunks += mutableListOf<String>()
    }
    return chunks.filter { it.isNotEmpty() }
}

/** [width] is where the terminal's lines end, so a line that reaches it goes on in the next one. */
private fun blocks(lines: List<String>, width: Int): List<Block> {
    val blocks = mutableListOf<Block>()
    val chunks = chunks(lines)
    chunks.forEachIndexed { index, chunk ->
        if (chunk.any { line -> line.any { it in BOX } }) {
            blocks += drawnTable(chunk) ?: Block.Code(unindent(chunk).joinToString("\n"))
            return@forEachIndexed
        }
        // A numbered line with normal text around it is the title of a section.
        val title = chunk.singleOrNull()?.trim()
        val alone = listOf(index - 1, index + 1).none { chunks.getOrNull(it)?.first()?.let(ITEM::containsMatchIn) == true }
        if (title != null && title[0].isDigit() && alone && index < chunks.lastIndex && HEADING.matches(title.substringAfter(". "))) {
            blocks += Block.Heading(title)
            return@forEachIndexed
        }
        var plain = mutableListOf<String>()
        fun finish() {
            if (plain.isEmpty()) return
            val joined = join(plain, width)
            // Claude Code puts this label behind its short updates.
            val only = joined.singleOrNull()?.trim()?.removeSuffix(" ·\u00a0summary")
            blocks += when {
                only == null -> Block.Code(unindent(plain).joinToString("\n"))
                COMMAND.containsMatchIn(only) && only.last() !in ".:?!" -> Block.Code(only)
                chunk.size == 1 && index < chunks.lastIndex && HEADING.matches(only) -> Block.Heading(only)
                else -> Block.Paragraph(only)
            }
            plain = mutableListOf()
        }

        var i = 0
        while (i < chunk.size) {
            val item = ITEM.find(chunk[i])
            if (item == null) {
                plain += chunk[i++]
                continue
            }
            finish()
            val indent = item.groupValues[1].length
            val own = mutableListOf(chunk[i++].drop(item.value.length))
            while (i < chunk.size && !ITEM.containsMatchIn(chunk[i]) && chunk[i].takeWhile { it == ' ' }.length > indent) {
                own += chunk[i++].trim()
            }
            blocks += Block.Item(marker(item.groupValues[2]), own.joinToString(" "), indent / 2)
        }
        finish()
    }
    return blocks
}

/** Joins the lines that were only broken because the terminal ended. */
private fun join(lines: List<String>, width: Int): List<String> {
    val joined = mutableListOf(lines.first())
    lines.zipWithNext { line, next ->
        // The text itself was indented by two more characters.
        val reached = line.length + INDENT + 1 + next.trim().substringBefore(' ').length
        if (reached > width - NEAR_EDGE) joined[joined.lastIndex] += " " + next.trim() else joined += next
    }
    return joined
}

private fun drawnTable(lines: List<String>): Block.Table? {
    if ('┬' !in lines.first() || '┴' !in lines.last()) return null
    val rows = mutableListOf(mutableListOf<List<String>>())
    for (line in lines.drop(1).dropLast(1).map { it.trim() }) {
        if (line.startsWith("├")) rows += mutableListOf<List<String>>()
        else rows.last() += line.removePrefix("│").removeSuffix("│").split("│").map { it.trim() }
    }
    val columns = rows.first().firstOrNull()?.size ?: return null
    if (rows.any { row -> row.isEmpty() || row.any { it.size != columns } }) return null
    return Block.Table(rows.map { row -> List(columns) { i -> row.map { it[i] }.filter { it.isNotEmpty() }.joinToString(" ") } })
}

/** The Markdown of an agent's last answer. */
fun markdownBlocks(text: String): List<Block> {
    val blocks = mutableListOf<Block>()
    val lines = text.lines()
    var i = 0
    while (i < lines.size) {
        val line = lines[i]
        val item = ITEM.find(line)
        when {
            line.isBlank() -> i++
            line.trimStart().startsWith("```") -> {
                val code = lines.drop(i + 1).takeWhile { !it.trimStart().startsWith("```") }
                blocks += Block.Code(code.joinToString("\n"))
                i += code.size + 2
            }
            line.startsWith("#") -> {
                blocks += Block.Heading(line.trimStart('#').trim())
                i++
            }
            line.startsWith("|") -> {
                val rows = lines.drop(i).takeWhile { it.startsWith("|") }
                val cells = rows.filterNot { row -> row.all { it in "|-: " } }
                    .map { row -> row.trim().trim('|').split("|").map { it.trim() } }
                val columns = cells.maxOfOrNull { it.size } ?: 0
                if (columns > 0) blocks += Block.Table(cells.map { row -> List(columns) { row.getOrElse(it) { "" } } })
                i += rows.size
            }
            item != null -> {
                blocks += Block.Item(marker(item.groupValues[2]), line.drop(item.value.length), minOf(item.groupValues[1].length / 2, 3))
                i++
            }
            else -> {
                val more = lines.drop(i).takeWhile {
                    it.isNotBlank() && !it.startsWith("#") && !it.startsWith("|") && !it.startsWith("```") && ITEM.find(it) == null
                }
                blocks += Block.Paragraph(more.joinToString("\n") { it.trim() })
                i += more.size
            }
        }
    }
    return blocks
}

private fun marker(sign: String) = if (sign[0].isDigit()) sign else "•"

private fun unindent(lines: List<String>): List<String> {
    val indent = lines.filter { it.isNotBlank() }.minOfOrNull { line -> line.takeWhile { it == ' ' }.length } ?: 0
    return lines.map { it.drop(indent).trimEnd() }
}

private const val MAX_PROMPT = 40
private const val MAX_MENU = 80
private const val MAX_TITLE_LINES = 3
private const val INDENT = 2
private const val OUTPUT_INDENT = "   "
private const val NEAR_EDGE = 4
private val YOU = setOf('❯', '›')
private val AGENT = setOf('●', '•', '⏺')
private const val BOX = "│┌└├╭╰┃"
private val RULE = Regex("""[─━]{20,}""")
private val TITLED_RULE = Regex("""[─━]{4,}.*[─━]{2,}""")
private val BUSY = Regex("""(?!• (?!Working))[✻✶✳✢✽·*•] ([^()]*…|Working)(?: ?\((.*)\))?""")
private val WORKED = Regex("""[✻✶✳✢✽·*─] (.* for (?:\d+[hms] ?)+.*?)[ ─]*""")
private val INTERRUPT_HINT = Regex(""" ?[·•] esc to interrupt""")
private val EXPAND_HINT = Regex(""" ?\(ctrl\+\w to \w+\)""")
private val MODE = Regex("""(?:auto|plan) mode on|accept edits on|bypass permissions on""")
private val OPTION = Regex("""^\s*[❯›]?\s*(\d{1,2})\. """)
private val PICKED = Regex("""^\s*[❯›]\s*\d{1,2}\. """)
private val CHECKBOX = Regex("""^\[.?]|^[☐☑☒◯◉]""")
private val CODEX_FOOTER = Regex("""^\s{2,}\S""")
private val LOGO = Regex("""[▐▛▜▝▘█]""")
private val OUTPUT = Regex("""^\s*[⎿└] {1,2}""")
private const val TOOL_VERBS = "Ran|Read|Edited|Searched|Listed|Wrote|Created|Updated|Fetched|Called|Used|Found|Recalled|Loaded"
private val COUNTED = Regex("""(?:$TOOL_VERBS) (?:for )?\d+ [a-z ]+(?:, .*[^.!?:])?(?: \(ctrl\+\w to \w+\))?""")
private val CALL = Regex("""[A-Z][\w-]*(?: [A-Z]\w*)?\(.*\)?""")
private val CODEX_STEP = Regex("""(?:Ran|Explored|Edited|Added|Deleted|Viewed|Searched) .*|Explored|Updated Plan""")
private val ITEM = Regex("""^(\s*)([-*•]|\d{1,2}\.) +(?=\S)""")
private val HEADING = Regex("""[A-Z0-9][^│]{1,58}[^.:;,?!…]""")
private val COMMAND = Regex("""^(?:\$ |(?:git|cargo|npm|npx|sudo|cd|adb|docker|curl|python3?|pip|make|ssh|apt|systemctl) \S)""")
