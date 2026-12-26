package dev.oxideck.app.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SmallFloatingActionButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import dev.oxideck.app.R
import dev.oxideck.app.link.Task
import kotlinx.coroutines.launch

/** Longer lines are hard to read on a tablet. */
internal val READABLE = 760.dp

/**
 * A conversation with an agent, which stays at its end unless the user scrolled up to read. [asking] is
 * its task if it waits for permission, and [onPick] answers a question with one of its options.
 */
@Composable
internal fun ChatView(
    chat: Conversation,
    asking: Task?,
    connected: Boolean,
    modifier: Modifier = Modifier,
    picking: Int? = null,
    onPick: (Int) -> Unit = {},
) {
    // The newest is the first item and at the bottom, so new messages don't move what is being read.
    val rows = remember(chat.entries) { keyed(chat.entries).asReversed() }
    val list = rememberLazyListState()
    val scope = rememberCoroutineScope()
    var following by remember { mutableStateOf(true) }
    LaunchedEffect(list.isScrollInProgress) {
        if (!list.isScrollInProgress) following = list.firstVisibleItemIndex == 0 && list.firstVisibleItemScrollOffset < NEAR_END
    }
    LaunchedEffect(chat, asking) { if (following) list.scrollToItem(0) }

    Box(modifier.fillMaxWidth()) {
        LazyColumn(
            Modifier.fillMaxSize(),
            list,
            contentPadding = PaddingValues(horizontal = 16.dp, vertical = 12.dp),
            reverseLayout = true,
            verticalArrangement = Arrangement.spacedBy(14.dp, Alignment.Bottom),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            item("now") {
                Box(Modifier.widthIn(max = READABLE).fillMaxWidth()) {
                    when {
                        asking != null -> ApprovalCard(asking, connected)
                        chat.menu != null -> MenuCard(chat.menu, connected && picking == null, picking, onPick)
                        chat.busy != null -> Busy(chat.busy)
                    }
                }
            }
            items(rows, { it.first }, { it.second::class }) { (_, entry) ->
                Box(Modifier.widthIn(max = READABLE).fillMaxWidth()) { EntryView(entry) }
            }
        }
        if (chat.entries.isEmpty() && chat.busy == null && chat.menu == null && asking == null) {
            Text(
                "Send a message to start.",
                Modifier.align(Alignment.Center).padding(20.dp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        if (!following) {
            SmallFloatingActionButton(
                {
                    following = true
                    scope.launch { list.scrollToItem(0) }
                },
                Modifier.align(Alignment.BottomEnd).padding(16.dp),
                containerColor = MaterialTheme.colorScheme.surfaceContainerHighest,
            ) { AppIcon(R.drawable.ic_chevron, "Go to the newest message", Modifier.rotate(90f)) }
        }
    }
}

/** Keys that stay the same while the last message grows and old ones disappear at the top. */
private fun keyed(entries: List<Entry>): List<Pair<String, Entry>> {
    val seen = mutableMapOf<String, Int>()
    // Counted from the end, because the start of the text is cut off as it grows.
    return entries.asReversed().map { entry ->
        val start = when (entry) {
            is Entry.You -> "you ${entry.text.take(60)}"
            is Entry.Says -> "says ${entry.blocks.first().toString().take(60)}"
            is Entry.Did -> "did ${entry.steps.first().title.take(60)}"
            is Entry.Note -> "note ${entry.text}"
        }
        val count = seen.merge(start, 1, Int::plus)
        "$count $start" to entry
    }.asReversed()
}

@Composable
private fun EntryView(entry: Entry) {
    val colors = MaterialTheme.colorScheme
    when (entry) {
        is Entry.You -> BoxWithConstraints(Modifier.fillMaxWidth(), Alignment.CenterEnd) {
            Surface(
                Modifier.widthIn(max = maxWidth * 0.86f),
                shape = RoundedCornerShape(20.dp, 20.dp, 6.dp, 20.dp),
                color = colors.primaryContainer,
                contentColor = colors.onPrimaryContainer,
            ) {
                SelectionContainer {
                    Text(entry.text, Modifier.padding(horizontal = 16.dp, vertical = 10.dp), style = MaterialTheme.typography.bodyLarge)
                }
            }
        }
        is Entry.Says -> Blocks(entry.blocks)
        is Entry.Did -> Steps(entry.steps)
        is Entry.Note -> Quiet(entry.text)
    }
}

/** Commands and edits take one line until someone wants to see them. */
@Composable
private fun Steps(steps: List<Step>) {
    var open by rememberSaveable { mutableStateOf(false) }
    val colors = MaterialTheme.colorScheme
    val hasMore = steps.size > 1 || steps.any { it.output.isNotEmpty() || it.title.length > 40 }
    Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(14.dp), color = colors.surfaceContainer) {
        Column {
            Row(
                Modifier.fillMaxWidth().clickable(enabled = hasMore, onClickLabel = if (open) "Hide" else "Show") { open = !open }
                    .heightIn(min = 48.dp).padding(horizontal = 14.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                AppIcon(R.drawable.ic_terminal, null, Modifier.size(18.dp))
                Text(
                    if (steps.size == 1) steps[0].title else "${steps.size} steps · ${steps.last().title}",
                    Modifier.weight(1f),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (hasMore) AppIcon(R.drawable.ic_chevron, null, Modifier.size(20.dp).rotate(if (open) 270f else 90f))
            }
            if (open) {
                steps.forEach { step ->
                    HorizontalDivider(color = colors.outlineVariant)
                    Column(Modifier.padding(horizontal = 14.dp, vertical = 10.dp), Arrangement.spacedBy(6.dp)) {
                        SelectionContainer { Text(step.title, style = MaterialTheme.typography.bodyMedium) }
                        if (step.output.isNotEmpty()) CodeText(step.output)
                    }
                }
            }
        }
    }
}

@Composable
private fun Busy(what: String) = Row(
    Modifier.padding(vertical = 4.dp),
    horizontalArrangement = Arrangement.spacedBy(10.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
    Text(what, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
private fun MenuCard(menu: Menu, enabled: Boolean, picking: Int?, onPick: (Int) -> Unit) {
    val colors = MaterialTheme.colorScheme
    Card(shape = MaterialTheme.shapes.large, colors = CardDefaults.cardColors(colors.primaryContainer, colors.onPrimaryContainer)) {
        Column(Modifier.fillMaxWidth().padding(16.dp), Arrangement.spacedBy(8.dp)) {
            Text("Needs you", style = MaterialTheme.typography.titleLarge)
            // What it is about is set in a little, usually a command. All of it has to be visible.
            menu.question.split(PARTS).filter { it.isNotBlank() }.forEach { part ->
                SelectionContainer {
                    if (part.startsWith(" ")) {
                        Surface(Modifier.fillMaxWidth(), RoundedCornerShape(12.dp), colors.background, colors.onBackground) {
                            Text(
                                part.trimIndent(),
                                Modifier.padding(12.dp),
                                fontFamily = FontFamily.Monospace,
                                style = MaterialTheme.typography.bodyMedium,
                            )
                        }
                    } else {
                        Text(part, style = MaterialTheme.typography.bodyLarge)
                    }
                }
            }
            if (menu.options.isEmpty()) Text("Open Terminal to answer this.", style = MaterialTheme.typography.bodyMedium)
            menu.options.forEachIndexed { index, option ->
                Surface(
                    { onPick(index) },
                    Modifier.fillMaxWidth(),
                    enabled,
                    shape = RoundedCornerShape(14.dp),
                    color = if (index == picking) colors.primary else colors.background,
                    contentColor = if (index == picking) colors.onPrimary else colors.onBackground,
                ) {
                    Row(Modifier.heightIn(min = 48.dp).padding(horizontal = 14.dp, vertical = 10.dp), Arrangement.spacedBy(10.dp)) {
                        Text("${index + 1}", color = if (index == picking) colors.onPrimary else colors.primary, fontWeight = FontWeight.Bold)
                        Text(option)
                    }
                }
            }
        }
    }
}

/** What an agent wrote. With [markdown] its signs for bold and code are applied. */
@Composable
internal fun Blocks(blocks: List<Block>, markdown: Boolean = false) = Column(Modifier.fillMaxWidth()) {
    val type = MaterialTheme.typography
    blocks.forEachIndexed { index, block ->
        val before = blocks.getOrNull(index - 1)
        val space = when {
            before == null -> 0.dp
            block is Block.Heading -> 18.dp
            block is Block.Item && before is Block.Item -> 6.dp
            else -> 10.dp
        }
        Box(Modifier.padding(top = space)) {
            when (block) {
                is Block.Paragraph -> SelectionContainer { Text(styled(block.text, markdown), style = type.bodyLarge) }
                is Block.Heading -> SelectionContainer {
                    Text(styled(block.text, markdown), Modifier.semantics { heading() }, style = type.titleMedium)
                }
                is Block.Item -> Row(Modifier.padding(start = 4.dp + 16.dp * block.depth), Arrangement.spacedBy(8.dp)) {
                    Text(block.marker, color = MaterialTheme.colorScheme.primary, style = type.bodyLarge)
                    SelectionContainer(Modifier.weight(1f)) { Text(styled(block.text, markdown), style = type.bodyLarge) }
                }
                is Block.Code -> CodeText(block.text)
                is Block.Table -> TableView(block.rows, markdown)
            }
        }
    }
}

/** Long lines scroll sideways, because breaking them makes code hard to read. */
@Composable
private fun CodeText(text: String) = Surface(
    Modifier.fillMaxWidth(),
    shape = RoundedCornerShape(12.dp),
    color = MaterialTheme.colorScheme.surfaceContainerLow,
) {
    SelectionContainer(Modifier.horizontalScroll(rememberScrollState()).padding(12.dp)) {
        Text(text, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall, softWrap = false)
    }
}

@Composable
private fun TableView(rows: List<List<String>>, markdown: Boolean) = Surface(
    Modifier.fillMaxWidth(),
    shape = RoundedCornerShape(12.dp),
    color = MaterialTheme.colorScheme.surfaceContainer,
) {
    // As wide as their text, up to a limit that keeps a second column visible on a phone.
    Row(Modifier.horizontalScroll(rememberScrollState()).padding(vertical = 6.dp)) {
        SelectionContainer { Grid(rows, markdown) }
    }
}

@Composable
private fun Grid(rows: List<List<String>>, markdown: Boolean) {
    val line = MaterialTheme.colorScheme.outlineVariant
    Layout(
        content = {
            rows.forEachIndexed { index, row ->
                row.forEach { cell ->
                    Text(
                        styled(cell, markdown),
                        Modifier.widthIn(max = 220.dp).padding(horizontal = 12.dp, vertical = 8.dp),
                        style = MaterialTheme.typography.bodyMedium,
                        fontWeight = if (index == 0) FontWeight.Bold else null,
                    )
                }
            }
            repeat(rows.size - 1) { Box(Modifier.background(line)) }
        },
    ) { parts, limits ->
        val columns = rows.first().size
        val cells = parts.take(rows.size * columns).map { it.measure(limits.copy(minWidth = 0, minHeight = 0)) }
        val widths = List(columns) { column -> rows.indices.maxOf { cells[it * columns + column].width } }
        val heights = rows.indices.map { row -> (0 until columns).maxOf { cells[row * columns + it].height } }
        val lines = parts.drop(cells.size).map {
            it.measure(Constraints.fixed(widths.sum(), 1.dp.roundToPx()))
        }
        layout(widths.sum(), heights.sum()) {
            var y = 0
            rows.indices.forEach { row ->
                var x = 0
                repeat(columns) { column ->
                    cells[row * columns + column].place(x, y)
                    x += widths[column]
                }
                y += heights[row]
                lines.getOrNull(row)?.place(0, y)
            }
        }
    }
}

/** Links can be opened. Bold text and code get their look if the text is [markdown]. */
@Composable
internal fun styled(text: String, markdown: Boolean): AnnotatedString {
    val color = MaterialTheme.colorScheme.primary
    val code = SpanStyle(fontFamily = FontFamily.Monospace, background = MaterialTheme.colorScheme.surfaceContainerHighest)
    return remember(text, markdown, color, code) {
        buildAnnotatedString {
            var end = 0
            for (match in (if (markdown) MARKS else LINK).findAll(text)) {
                append(text, end, match.range.first)
                val found = match.value
                when {
                    found.startsWith("**") -> withStyle(SpanStyle(fontWeight = FontWeight.Bold)) { append(found.trim('*').replace("`", "")) }
                    found.startsWith("`") -> withStyle(code) { append(found.trim('`')) }
                    else -> withLink(
                        LinkAnnotation.Url(found, TextLinkStyles(SpanStyle(color, textDecoration = TextDecoration.Underline))),
                    ) { append(found) }
                }
                end = match.range.last + 1
            }
            append(text, end, text.length)
        }
    }
}

private const val NEAR_END = 80
private val PARTS = Regex("""\n\s*\n""")
private const val URL = """https?://[^\s<>"'`)\]]*[^\s<>"'`)\].,:;!?*]"""
private val LINK = Regex(URL)
private val MARKS = Regex("""\*\*[^*\n]+\*\*|`[^`\n]+`|$URL""")
