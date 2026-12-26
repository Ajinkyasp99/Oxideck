package dev.oxideck.app.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import dev.oxideck.app.R
import dev.oxideck.app.app
import dev.oxideck.app.link.FromHub
import dev.oxideck.app.link.HubSocket
import dev.oxideck.app.link.LinkState
import dev.oxideck.app.link.Pane
import dev.oxideck.app.link.PaneState
import dev.oxideck.app.link.Project
import dev.oxideck.app.link.ToHub
import java.io.IOException
import kotlinx.coroutines.delay

/** Everything open in OxiShell on the laptop. Only connected while it is visible. [open] is shown next to it. */
@Composable
fun OxishellScreen(open: Long?, onOpen: (pane: Long, title: String) -> Unit) {
    val laptop = LocalContext.current.app.laptop
    val state by laptop.state.collectAsStateWithLifecycle()
    val connected = state is LinkState.Connected
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    var socket by remember { mutableStateOf<HubSocket?>(null) }
    var shown by remember { mutableStateOf<FromHub.Oxishell?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(connected) {
        if (!connected) return@LaunchedEffect
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                try {
                    laptop.openConnection().use { opened ->
                        opened.send(ToHub.OpenOxishell)
                        socket = opened
                        while (true) {
                            when (val message = opened.receiveMessage()) {
                                is FromHub.Oxishell -> shown = message
                                is FromHub.TabOpened -> onOpen(message.pane, "New tab")
                                is FromHub.Error -> problem = message.message
                                else -> Unit
                            }
                        }
                    }
                } catch (_: IOException) {
                    delay(RETRY_MS)
                } finally {
                    socket = null
                }
            }
        }
    }

    val projects = shown?.projects.orEmpty()
    Page("OxiShell", onBack = null, subtitle = { if (projects.isNotEmpty()) Counted(projects) }) {
        problem?.let { Text(it, Modifier.padding(horizontal = 20.dp), color = MaterialTheme.colorScheme.error) }
        val current = shown
        when {
            current == null -> Text(if (connected) "Loading…" else "Not connected", Modifier.padding(20.dp))
            !current.running -> Text("OxiShell isn't open on the laptop.", Modifier.padding(20.dp))
            else -> ProjectList(
                current.projects,
                enabled = socket != null,
                open = open,
                onOpen = onOpen,
                onNewTab = {
                    problem = null
                    socket?.send(ToHub.NewTab(it))
                },
            )
        }
    }
}

@Composable
private fun Counted(projects: List<Project>) {
    fun count(number: Int, word: String) = "$number $word" + if (number == 1) "" else "s"
    val panes = projects.flatMap { it.tabs }.flatMap { it.panes }
    val waiting = panes.count { it.state == PaneState.Waiting }
    Text(
        listOfNotNull(
            if (waiting == 0) null else if (waiting == 1) "1 needs you" else "$waiting need you",
            count(panes.count { it.agent != null }, "agent"),
            count(panes.count { it.agent == null }, "terminal"),
        ).joinToString(" · "),
        style = MaterialTheme.typography.bodyMedium,
        color = if (waiting > 0) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

/** Projects with an agent that waits for the user come first. */
@Composable
internal fun ProjectList(
    projects: List<Project>,
    enabled: Boolean,
    open: Long? = null,
    onOpen: (pane: Long, title: String) -> Unit,
    onNewTab: (project: Long) -> Unit,
) {
    val sorted = projects.sortedByDescending { project ->
        project.tabs.any { tab -> tab.panes.any { it.state == PaneState.Waiting } }
    }
    LazyColumn(
        contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        items(sorted, key = { it.id }) { project ->
            Card(Modifier.animateItem(), colors = CardDefaults.cardColors(MaterialTheme.colorScheme.surfaceContainer)) {
                Row(
                    Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp, top = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text(
                            project.name,
                            style = MaterialTheme.typography.titleLarge,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        project.branch?.let { Quiet(it) }
                    }
                    IconButton({ onNewTab(project.id) }, enabled = enabled) { AppIcon(R.drawable.ic_add, "New tab") }
                }
                val (agents, terminals) = numbered(project).partition { (_, pane) -> pane.agent != null }
                Column(Modifier.padding(8.dp), Arrangement.spacedBy(6.dp)) {
                    agents.forEach { (name, pane) ->
                        val title = "${agentName(pane)} · ${project.name}"
                        AgentRow(name, pane, selected = pane.id == open) { onOpen(pane.id, title) }
                    }
                    if (terminals.isNotEmpty()) {
                        FlowRow(Modifier.padding(horizontal = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            terminals.forEach { (name, pane) ->
                                val title = taskOf(pane).ifEmpty { name }
                                TerminalChip(title, pane, selected = pane.id == open) { onOpen(pane.id, title) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/** All terminals of a project. Those with the same name get a number. */
internal fun numbered(project: Project): List<Pair<String, Pane>> {
    val panes = project.tabs.flatMap { tab -> tab.panes.map { tab.name to it } }
    return panes.mapIndexed { index, (name, pane) ->
        val number = panes.take(index + 1).count { it.first == name }
        (if (panes.count { it.first == name } > 1) "$name $number" else name) to pane
    }
}

private fun agentName(pane: Pane) = pane.agent.orEmpty().replaceFirstChar { it.uppercase() }

/** What the program calls itself, without the sign that agents put in front to show that they work. */
internal fun taskOf(pane: Pane) = pane.title.trimStart { !it.isLetterOrDigit() && it !in "~/([\"'" }.trim()

/** An agent, with what it works on. */
@Composable
private fun AgentRow(tab: String, pane: Pane, selected: Boolean, onOpen: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    val waiting = pane.state == PaneState.Waiting
    Surface(
        onOpen,
        Modifier.fillMaxWidth().semantics { this.selected = selected },
        shape = RoundedCornerShape(14.dp),
        color = if (waiting) colors.primaryContainer else colors.surfaceContainerHigh,
        border = if (selected) BorderStroke(2.dp, colors.primary) else null,
    ) {
        Row(
            Modifier.heightIn(min = 60.dp).padding(horizontal = 14.dp, vertical = 10.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            val (word, color) = when (pane.state) {
                PaneState.Running -> "Working" to colors.primary
                PaneState.Waiting -> "Needs you" to colors.primary
                PaneState.Idle -> "Done" to Good
                null -> null to colors.outline
            }
            Dot(color)
            Column(Modifier.weight(1f)) {
                val name = agentName(pane)
                val task = taskOf(pane)
                Text(
                    task.ifEmpty { name },
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    listOfNotNull(name.takeIf { task.isNotEmpty() }, tab.takeIf { it != name && it != task }, ports(pane))
                        .joinToString(" · "),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            word?.let { Text(it, color = color, style = MaterialTheme.typography.labelLarge) }
        }
    }
}

/** There can be many terminals, and they matter less than the agents. */
@Composable
private fun TerminalChip(title: String, pane: Pane, selected: Boolean, onOpen: () -> Unit) = FilterChip(
    selected,
    onOpen,
    label = {
        Text(
            listOfNotNull(title, ports(pane)).joinToString(" · "),
            Modifier.widthIn(max = 200.dp),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    },
    leadingIcon = { AppIcon(R.drawable.ic_terminal, null, Modifier.size(18.dp)) },
    colors = FilterChipDefaults.filterChipColors(iconColor = MaterialTheme.colorScheme.onSurfaceVariant),
)

private fun ports(pane: Pane) = pane.ports.takeIf { it.isNotEmpty() }?.joinToString(prefix = "port ")

private const val RETRY_MS = 1_000L
