package dev.oxideck.app.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.oxideck.app.app
import dev.oxideck.app.link.Approval
import dev.oxideck.app.link.Session
import dev.oxideck.app.link.Task
import dev.oxideck.app.link.TaskState
import dev.oxideck.app.link.ToHub
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import java.io.IOException

/** Which agents the list shows. */
private enum class Shown(val label: String) { All("All"), Active("Active"), Finished("Finished") }

private val Task.active get() = state == TaskState.Running || state == TaskState.Waiting

/** What the agents on the laptop are doing. */
@Composable
fun TaskList(connected: Boolean, onOpenSession: (String) -> Unit, onOpenPane: (id: Long, title: String) -> Unit) {
    val laptop = LocalContext.current.app.laptop
    val tasks by laptop.tasks.collectAsStateWithLifecycle()
    val sessions by laptop.sessions.collectAsStateWithLifecycle()
    AgentList(tasks, sessions, connected, onOpenSession, onOpenPane)
}

@Composable
internal fun AgentList(
    tasks: List<Task>,
    sessions: List<Session>,
    connected: Boolean,
    onOpenSession: (String) -> Unit,
    onOpenPane: (id: Long, title: String) -> Unit,
) {
    var shown by rememberSaveable { mutableStateOf(Shown.All) }
    var reading by rememberSaveable { mutableStateOf<String?>(null) }
    val open = sessions.map { it.id }.toSet()
    // An agent that was just started has no task yet.
    val fresh = sessions.filter { session -> tasks.none { it.session == session.id } }

    val (asking, others) = tasks.partition { it.approvals.isNotEmpty() }
    val (active, finished) = others.partition { it.active }

    fun opener(task: Task): (() -> Unit)? {
        val session = task.session?.takeIf { it in open }
        return when {
            session != null -> ({ onOpenSession(session) })
            task.pane != null -> ({ onOpenPane(task.pane, "${task.agent.label} · ${task.folder.substringAfterLast('/')}") })
            else -> null
        }
    }

    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        asking.forEach { key(it.id) { ApprovalCard(it, connected) } }
        Text("Agents", Modifier.padding(start = 4.dp, top = 8.dp), style = MaterialTheme.typography.titleLarge)
        if (others.isEmpty() && fresh.isEmpty()) {
            Text(
                "Claude Code and Codex tasks on the laptop show up here.",
                Modifier.padding(horizontal = 4.dp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        } else {
            ShownTabs(shown, active.size + fresh.size, finished.size) { shown = it }
        }
        if (shown != Shown.Finished) {
            fresh.forEach { key(it.id) { FreshSession(it, connected) { onOpenSession(it.id) } } }
        }
        val listed = when (shown) {
            Shown.All -> others
            Shown.Active -> active
            Shown.Finished -> finished
        }
        listed.sortedByDescending { it.state == TaskState.Waiting }.forEach { task ->
            key(task.id) { TaskCard(task, connected, opener(task)) { reading = task.id } }
        }
    }

    others.find { it.id == reading }?.let { task ->
        val onOpen = opener(task)
        TaskSheet(
            task,
            connected,
            onOpen = onOpen?.let {
                {
                    reading = null
                    it()
                }
            },
            onClose = { reading = null },
        )
    }
}

@Composable
private fun ShownTabs(shown: Shown, active: Int, finished: Int, onShow: (Shown) -> Unit) {
    Row(
        Modifier.horizontalScroll(rememberScrollState()).selectableGroup(),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Shown.entries.forEach { choice ->
            val count = when (choice) {
                Shown.All -> active + finished
                Shown.Active -> active
                Shown.Finished -> finished
            }
            FilterChip(choice == shown, { onShow(choice) }, { Text("${choice.label} $count") })
        }
    }
}

@Composable
private fun FreshSession(session: Session, connected: Boolean, onOpen: () -> Unit) {
    Card(colors = CardDefaults.cardColors(MaterialTheme.colorScheme.surfaceContainer)) {
        Column(Modifier.fillMaxWidth().padding(16.dp)) {
            Text(label(session), style = MaterialTheme.typography.titleMedium)
            Quiet("Ready for a message")
            OutlinedButton(onOpen, Modifier.padding(top = 8.dp), enabled = connected) { Text("Open") }
        }
    }
}

/** An agent that waits for permission. */
@Composable
internal fun ApprovalCard(task: Task, connected: Boolean) {
    val colors = MaterialTheme.colorScheme
    Card(shape = MaterialTheme.shapes.large, colors = CardDefaults.cardColors(colors.primary, colors.onPrimary)) {
        Column(Modifier.fillMaxWidth().padding(18.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("${task.agent.label} needs you", Modifier.weight(1f), style = MaterialTheme.typography.titleLarge)
                Text(ago(task.updated), style = MaterialTheme.typography.bodyMedium)
            }
            if (task.title.isNotEmpty()) {
                Text(task.title, Modifier.padding(top = 2.dp), maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            task.approvals.forEach { ApprovalView(it, connected) }
        }
    }
}

/** One agent, always small. Its whole answer is in the [TaskSheet]. */
@Composable
private fun TaskCard(task: Task, connected: Boolean, onOpen: (() -> Unit)?, onRead: () -> Unit) {
    val waiting = task.state == TaskState.Waiting
    val colors = MaterialTheme.colorScheme
    Card(onRead, colors = CardDefaults.cardColors(if (waiting) colors.primaryContainer else colors.surfaceContainer)) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 14.dp)) {
            TaskHeader(task, titleLines = 1)
            if (!waiting) return@Column
            if (task.detail.isNotEmpty()) {
                Text(
                    styled(task.detail, markdown = true),
                    Modifier.padding(top = 10.dp),
                    maxLines = 4,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (onOpen != null) {
                FilledTonalButton(onOpen, Modifier.padding(top = 10.dp), connected) { Text("Open and reply") }
            } else {
                Text("Answer it on the laptop.", Modifier.padding(top = 10.dp), color = colors.onSurfaceVariant)
            }
        }
    }
}

@Composable
private fun TaskHeader(task: Task, titleLines: Int, modifier: Modifier = Modifier) {
    val colors = MaterialTheme.colorScheme
    val (word, color) = when (task.state) {
        TaskState.Running -> "Running" to colors.primary
        TaskState.Waiting -> "Needs you" to colors.primary
        TaskState.Done -> "Done" to Good
        TaskState.Failed -> "Failed" to colors.error
        TaskState.Stopped -> "Stopped" to colors.onSurfaceVariant
    }
    Row(modifier, Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Dot(color)
        Column(Modifier.weight(1f)) {
            Text(
                task.title.ifEmpty { "Untitled task" },
                style = MaterialTheme.typography.titleMedium,
                maxLines = titleLines,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                "${task.agent.label} · ${task.folder.substringAfterLast('/')} · ${ago(task.updated)}",
                style = MaterialTheme.typography.bodyMedium,
                color = colors.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Text(word, color = color, style = MaterialTheme.typography.labelLarge)
    }
}

/** The whole answer. Only the answer scrolls, so the button below it is always in reach. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun TaskSheet(task: Task, connected: Boolean, onOpen: (() -> Unit)?, onClose: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    ModalBottomSheet(
        onDismissRequest = onClose,
        // Half open, the button would be below the edge of the screen.
        sheetState = rememberBottomSheetState(SheetValue.Hidden, setOf(SheetValue.Hidden, SheetValue.Expanded)),
        containerColor = colors.surfaceContainer,
    ) {
        TaskHeader(task, titleLines = 3, Modifier.padding(horizontal = 20.dp))
        Column(
            Modifier.testTag("answer").weight(1f, fill = false).fillMaxWidth()
                .verticalScroll(rememberScrollState()).padding(horizontal = 20.dp, vertical = 16.dp),
        ) {
            if (task.detail.isNotEmpty()) {
                Blocks(remember(task.detail) { markdownBlocks(task.detail) }, markdown = true)
            } else {
                Text(if (task.state == TaskState.Running) "Still working on it." else "No answer.", color = colors.onSurfaceVariant)
            }
        }
        HorizontalDivider(color = colors.outlineVariant)
        Box(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 12.dp)) {
            if (onOpen != null) {
                Button(onOpen, Modifier.fillMaxWidth().heightIn(min = 50.dp), connected) { Text("Open and reply") }
            } else {
                Text("It runs outside OxiShell, so reply on the laptop.", color = colors.onSurfaceVariant)
            }
        }
    }
}

/** Shows everything that would be allowed, however long it is. */
@Composable
internal fun ApprovalView(approval: Approval, connected: Boolean) {
    val laptop = LocalContext.current.app.laptop
    val scope = rememberCoroutineScope()
    var sending by remember(approval.id) { mutableStateOf(false) }
    var problem by remember(approval.id) { mutableStateOf<String?>(null) }
    val scroll = rememberScrollState()
    var readAll by remember(approval) { mutableStateOf(false) }
    // The largest value means that the text was not measured yet.
    LaunchedEffect(approval) {
        snapshotFlow { scroll.maxValue != Int.MAX_VALUE && scroll.value >= scroll.maxValue }.first { it }
        readAll = true
    }

    fun decide(allow: Boolean) {
        sending = true
        scope.launch {
            try {
                laptop.ask(ToHub.Decide(approval.id, allow))
            } catch (error: IOException) {
                problem = error.message
                sending = false
            }
        }
    }

    Column(Modifier.padding(top = 12.dp)) {
        Text("${approval.tool} in ${approval.folder}", style = MaterialTheme.typography.bodyMedium)
        Surface(
            Modifier.fillMaxWidth().padding(vertical = 8.dp),
            shape = RoundedCornerShape(14.dp),
            color = MaterialTheme.colorScheme.background,
        ) {
            SelectionContainer(Modifier.testTag("request").heightIn(max = 320.dp).verticalScroll(scroll)) {
                Text(
                    approval.request,
                    Modifier.padding(12.dp),
                    fontFamily = FontFamily.Monospace,
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
        }
        if (!readAll) {
            Text("Scroll down to read all of it before you allow it.", style = MaterialTheme.typography.bodyMedium)
        }
        problem?.let { Text(it, fontWeight = FontWeight.Bold) }
        Row(Modifier.padding(top = 4.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            val enabled = connected && !sending
            val ink = MaterialTheme.colorScheme.onPrimary
            val size = Modifier.weight(1f).height(50.dp)
            OutlinedButton(
                { decide(false) },
                size,
                enabled,
                colors = ButtonDefaults.outlinedButtonColors(contentColor = ink),
                border = BorderStroke(2.dp, ink),
            ) { Text("Deny") }
            Button(
                { decide(true) },
                size,
                enabled && readAll,
                colors = ButtonDefaults.buttonColors(ink, MaterialTheme.colorScheme.onPrimaryContainer),
            ) { Text("Allow") }
        }
    }
}

fun label(session: Session): String {
    val agent = session.program.replaceFirstChar { it.uppercase() }
    return "$agent · ${session.folder.substringAfterLast('/')}"
}
