package dev.oxideck.app.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.oxideck.app.Shared
import dev.oxideck.app.app
import dev.oxideck.app.link.LinkState
import dev.oxideck.app.link.ToHub
import kotlinx.coroutines.launch
import java.io.IOException

private sealed interface Target {
    data object Shelf : Target
    data object Downloads : Target
    data class Agent(val session: String) : Target
}

/** Shown when another app shares something with OxiDeck. */
@Composable
fun SendDialog(shared: Shared, onDone: () -> Unit) {
    val app = LocalContext.current.app
    val scope = rememberCoroutineScope()
    val sessions by app.laptop.sessions.collectAsStateWithLifecycle()
    val state by app.laptop.state.collectAsStateWithLifecycle()
    val transfers by app.transfers.list.collectAsStateWithLifecycle()
    var target by remember(shared) { mutableStateOf<Target>(Target.Shelf) }
    var message by remember(shared) { mutableStateOf("") }
    var sent by remember(shared) { mutableStateOf(false) }
    var problem by remember(shared) { mutableStateOf<String?>(null) }

    fun send() {
        when (val to = target) {
            Target.Downloads -> shared.files.forEach { app.transfers.upload(it, "Downloads") }
            Target.Shelf -> shared.files.forEach { app.transfers.uploadToShelf(it) }
            is Target.Agent -> shared.files.forEach { app.transfers.uploadToShelf(it, to.session, message.trim()) }
        }
        if (shared.text == null) {
            sent = true
            return
        }
        scope.launch {
            try {
                app.laptop.ask(ToHub.ShelfAddText(shared.text))
                onDone()
            } catch (error: IOException) {
                problem = error.message
            }
        }
    }

    AlertDialog(
        onDismissRequest = onDone,
        title = {
            val what = when {
                shared.text != null -> "this text"
                shared.files.size == 1 -> "this file"
                else -> "${shared.files.size} files"
            }
            Text("Send $what to the laptop?")
        },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                if (sent) {
                    transfers.takeLast(shared.files.size).forEach { TransferRow(it) }
                    return@Column
                }
                Choice("Shelf", target == Target.Shelf) { target = Target.Shelf }
                if (shared.text == null) {
                    Choice("Downloads folder", target == Target.Downloads) { target = Target.Downloads }
                }
                // Several files in one go would each start their own answer.
                if (shared.files.size == 1) {
                    sessions.forEach {
                        Choice(label(it), target == Target.Agent(it.id)) { target = Target.Agent(it.id) }
                    }
                }
                if (target is Target.Agent) {
                    OutlinedTextField(
                        message,
                        { message = it },
                        Modifier.fillMaxWidth().padding(top = 8.dp),
                        label = { Text("Message (optional)") },
                        maxLines = 4,
                    )
                }
                problem?.let { Text(it, Modifier.padding(top = 8.dp)) }
            }
        },
        confirmButton = {
            if (sent) {
                TextButton(onDone) { Text("Close") }
            } else {
                TextButton(::send, enabled = state is LinkState.Connected) { Text("Send") }
            }
        },
        dismissButton = { if (!sent) TextButton(onDone) { Text("Cancel") } },
    )
}

@Composable
private fun Choice(label: String, selected: Boolean, onSelect: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().selectable(selected, role = Role.RadioButton, onClick = onSelect)
            .padding(vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        RadioButton(selected, onClick = null)
        Text(label, Modifier.padding(start = 12.dp))
    }
}
