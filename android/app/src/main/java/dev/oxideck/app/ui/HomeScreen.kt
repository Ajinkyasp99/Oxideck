package dev.oxideck.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.oxideck.app.R
import dev.oxideck.app.app
import dev.oxideck.app.link.LinkState

@Composable
fun HomeScreen(
    state: LinkState,
    onOpenSession: (String) -> Unit,
    onOpenPane: (id: Long, title: String) -> Unit,
    onControl: () -> Unit,
) {
    val laptop = LocalContext.current.app.laptop
    var askForget by remember { mutableStateOf(false) }

    Page(
        "Home",
        onBack = null,
        actions = { HomeMenu(onControl, onForget = { askForget = true }) },
        subtitle = { LaptopLine(state) },
    ) {
        Column(
            Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            when (state) {
                LinkState.NoWifi ->
                    Trouble("No Wi-Fi", "Connect to the same Wi-Fi as your laptop.", laptop::retry)
                LinkState.LaptopNotFound -> Trouble(
                    "Laptop not found",
                    "It may be off, asleep or on another network. OxiDeck keeps trying.",
                    laptop::retry,
                )
                else -> Unit
            }
            AlertSetup()
            TaskList(state is LinkState.Connected, onOpenSession, onOpenPane)
            Spacer(Modifier.height(20.dp))
        }
    }

    if (askForget) {
        AlertDialog(
            onDismissRequest = { askForget = false },
            title = { Text("Forget this laptop?") },
            text = { Text("To use it again, you have to scan a new code on the laptop.") },
            confirmButton = {
                TextButton({
                    askForget = false
                    laptop.forget()
                }) { Text("Forget") }
            },
            dismissButton = { TextButton({ askForget = false }) { Text("Keep") } },
        )
    }
}

@Composable
private fun HomeMenu(onControl: () -> Unit, onForget: () -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        IconButton({ open = true }) { AppIcon(R.drawable.ic_more, "More") }
        DropdownMenu(open, onDismissRequest = { open = false }) {
            DropdownMenuItem(text = { Text("Control from the laptop") }, onClick = {
                open = false
                onControl()
            })
            DropdownMenuItem(text = { Text("Forget this laptop") }, onClick = {
                open = false
                onForget()
            })
        }
    }
}

/** The laptop's name and how it is doing. */
@Composable
private fun LaptopLine(state: LinkState) {
    val saved by LocalContext.current.app.laptop.saved.collectAsStateWithLifecycle()
    val battery = (state as? LinkState.Connected)?.status?.battery
    val about = when (state) {
        is LinkState.Connected -> battery?.let { "${it.percent}%" + if (it.charging) " charging" else "" }
        LinkState.NoWifi, LinkState.LaptopNotFound -> "not connected"
        else -> "connecting…"
    }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Dot(if (state is LinkState.Connected) Good else MaterialTheme.colorScheme.outline)
        Text(
            listOfNotNull(saved?.name, about).joinToString(" · "),
            Modifier.padding(start = 8.dp),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
private fun Trouble(title: String, help: String, onRetry: () -> Unit) {
    Card(colors = CardDefaults.cardColors(MaterialTheme.colorScheme.surfaceContainer)) {
        Column(Modifier.fillMaxWidth().padding(start = 16.dp, top = 16.dp, end = 16.dp, bottom = 4.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            Text(help, Modifier.padding(top = 4.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
            TextButton(onRetry) { Text("Try again") }
        }
    }
}
