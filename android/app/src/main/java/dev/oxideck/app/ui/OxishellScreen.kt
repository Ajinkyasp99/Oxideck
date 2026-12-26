package dev.oxideck.app.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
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
import kotlinx.coroutines.delay
import java.io.IOException

/** Everything open in OxiShell on the laptop. Only connected while it is visible. */
@Composable
fun OxishellScreen(onOpen: (pane: Long, title: String) -> Unit) {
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
    val tabs = projects.sumOf { it.tabs.size }
    Page("OxiShell", onBack = null, subtitle = { if (tabs > 0) Counted(projects.size, tabs) }) {
        problem?.let { Text(it, Modifier.padding(horizontal = 20.dp), color = MaterialTheme.colorScheme.error) }
        val current = shown
        when {
            current == null -> Text(if (connected) "Loading…" else "Not connected", Modifier.padding(20.dp))
            !current.running -> Text("OxiShell isn't open on the laptop.", Modifier.padding(20.dp))
            else -> ProjectList(
                current.projects,
                enabled = socket != null,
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
private fun Counted(projects: Int, tabs: Int) {
    fun count(number: Int, word: String) = "$number $word" + if (number == 1) "" else "s"
    Text(
        "${count(projects, "project")}, ${count(tabs, "tab")}",
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
internal fun ProjectList(
    projects: List<Project>,
    enabled: Boolean,
    onOpen: (pane: Long, title: String) -> Unit,
    onNewTab: (project: Long) -> Unit,
) {
    LazyColumn(
        contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        items(projects, key = { it.id }) { project ->
            Card(colors = CardDefaults.cardColors(MaterialTheme.colorScheme.surfaceContainer)) {
                Row(
                    Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp, top = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text(project.name, style = MaterialTheme.typography.titleLarge)
                        project.branch?.let { Quiet(it) }
                    }
                    IconButton({ onNewTab(project.id) }, enabled = enabled) { AppIcon(R.drawable.ic_add, "New tab") }
                }
                numbered(project).forEach { (name, pane) -> PaneRow(name, pane) { onOpen(pane.id, name) } }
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

@Composable
private fun PaneRow(tab: String, pane: Pane, onOpen: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Row(
        Modifier.fillMaxWidth().clickable(onClick = onOpen).heightIn(min = 56.dp)
            .padding(horizontal = 16.dp, vertical = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Surface(shape = RoundedCornerShape(12.dp), color = colors.surfaceContainerHigh) {
            AppIcon(R.drawable.ic_terminal, null, Modifier.padding(10.dp).size(20.dp))
        }
        Column(Modifier.weight(1f)) {
            Text(tab, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            val about = listOfNotNull(
                pane.agent?.replaceFirstChar { it.uppercase() },
                pane.title.takeIf { it.isNotBlank() && !tab.startsWith(it) },
                pane.ports.takeIf { it.isNotEmpty() }?.joinToString(prefix = "port "),
            )
            if (about.isNotEmpty()) {
                Text(
                    about.joinToString(" · "),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.onSurfaceVariant,
                )
            }
        }
        when (pane.state) {
            PaneState.Running -> Text("Running", color = colors.primary, style = MaterialTheme.typography.labelLarge)
            PaneState.Waiting -> Text("Needs you", color = colors.primary, style = MaterialTheme.typography.labelLarge)
            PaneState.Idle -> Text("Done", color = Good, style = MaterialTheme.typography.labelLarge)
            null -> Unit
        }
        AppIcon(R.drawable.ic_chevron, null, Modifier.size(20.dp))
    }
}

private const val RETRY_MS = 1_000L
