package dev.oxideck.app.ui

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.text.format.Formatter
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenMultipleDocuments
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.oxideck.app.R
import dev.oxideck.app.app
import dev.oxideck.app.link.ItemKind
import dev.oxideck.app.link.LinkState
import dev.oxideck.app.link.ShelfItem
import dev.oxideck.app.link.ToHub
import kotlinx.coroutines.launch
import java.io.IOException

/** The last texts, pictures and files from all three devices. */
@Composable
fun ShelfScreen() {
    val context = LocalContext.current
    val app = context.app
    val scope = rememberCoroutineScope()
    val items by app.laptop.shelf.collectAsStateWithLifecycle()
    val state by app.laptop.state.collectAsStateWithLifecycle()
    val connected = state is LinkState.Connected
    val transfers by app.transfers.list.collectAsStateWithLifecycle()
    var askClear by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }

    fun tell(message: ToHub) {
        scope.launch {
            problem = try {
                app.laptop.ask(message)
                null
            } catch (error: IOException) {
                error.message
            }
        }
    }

    val choose = rememberLauncherForActivityResult(OpenMultipleDocuments()) { uris ->
        uris.forEach { app.transfers.uploadToShelf(it) }
    }

    Page("Shelf", onBack = null, actions = {
        TextButton({ askClear = true }, enabled = connected && items.isNotEmpty()) { Text("Clear all") }
    }) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 8.dp)) {
            Button(
                {
                    problem = sendCopied(context, onText = { tell(ToHub.ShelfAddText(it)) })
                },
                Modifier.weight(1f),
                enabled = connected,
            ) { Text("Send copied") }
            OutlinedButton(
                { choose.launch(arrayOf("*/*")) },
                Modifier.weight(1f).padding(start = 12.dp),
                enabled = connected,
            ) { Text("Add files") }
        }
        problem?.let {
            Text(it, Modifier.padding(horizontal = 20.dp, vertical = 8.dp), color = MaterialTheme.colorScheme.primary)
        }
        if (items.isEmpty()) {
            Text(
                "Everything you copy on the laptop shows up here.",
                Modifier.padding(20.dp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        LazyColumn(Modifier.weight(1f)) {
            items(items, key = { it.id }) { item ->
                ShelfRow(item, connected, onDelete = { tell(ToHub.ShelfDelete(item.id)) })
            }
        }
        TransferList(transfers, onClear = app.transfers::clearFinished)
    }

    if (askClear) {
        AlertDialog(
            onDismissRequest = { askClear = false },
            title = { Text("Clear the shelf?") },
            text = { Text("This deletes all ${items.size} items on the shelf, for every device.") },
            confirmButton = {
                TextButton({
                    askClear = false
                    tell(ToHub.ShelfClear)
                }) { Text("Clear all") }
            },
            dismissButton = { TextButton({ askClear = false }) { Text("Cancel") } },
        )
    }
}

@Composable
private fun ShelfRow(item: ShelfItem, connected: Boolean, onDelete: () -> Unit) {
    val context = LocalContext.current
    val transfers = context.app.transfers

    fun use() {
        if (item.kind != ItemKind.Text) {
            transfers.openFromShelf(item) { openFile(context, it) }
        } else if (item.text != null && item.size <= item.text.encodeToByteArray().size) {
            copy(context, item.text)
        } else {
            // Only the start came with the list.
            transfers.openFromShelf(item) { copy(context, it.readText()) }
        }
    }

    ListItem(
        headlineContent = {
            Text(item.text?.trim() ?: item.name, maxLines = 3, overflow = TextOverflow.Ellipsis)
        },
        supportingContent = {
            val size = if (item.kind == ItemKind.Text) "" else " · ${Formatter.formatShortFileSize(context, item.size)}"
            Text("${item.from} · ${ago(item.time)}$size")
        },
        leadingContent = {
            val icon = when (item.kind) {
                ItemKind.Text -> R.drawable.ic_text
                ItemKind.Image -> R.drawable.ic_image
                ItemKind.File -> R.drawable.ic_file
            }
            AppIcon(icon, null)
        },
        trailingContent = {
            Box {
                var open by remember { mutableStateOf(false) }
                IconButton({ open = true }, enabled = connected) { AppIcon(R.drawable.ic_more, "More") }
                DropdownMenu(open, onDismissRequest = { open = false }) {
                    if (item.kind != ItemKind.Text) {
                        DropdownMenuItem({ Text("Save to Downloads") }, onClick = {
                            open = false
                            transfers.downloadFromShelf(item)
                        })
                    }
                    DropdownMenuItem({ Text("Delete") }, onClick = {
                        open = false
                        onDelete()
                    })
                }
            }
        },
        modifier = Modifier.clickable(
            enabled = connected,
            onClickLabel = if (item.kind == ItemKind.Text) "Copy" else "Open",
            onClick = ::use,
        ),
    )
}

/** Android shows by itself that something was copied. */
private fun copy(context: Context, text: String) =
    context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("OxiDeck", text))

/** Sends what was copied on this device. Returns a message if that isn't possible. */
internal fun sendCopied(context: Context, onText: (String) -> Unit): String? {
    val clip = context.getSystemService(ClipboardManager::class.java).primaryClip
        ?: return "Nothing is copied."
    if (clip.description.extras?.getBoolean(ClipDescription.EXTRA_IS_SENSITIVE) == true) {
        return "This is marked as a password, so it was not sent."
    }
    val item = clip.getItemAt(0)
    val uri = item.uri
    val text = item.text?.toString()
    when {
        uri != null && uri.scheme == "content" -> context.app.transfers.uploadToShelf(uri)
        text.isNullOrEmpty() -> return "Nothing is copied."
        text.encodeToByteArray().size > MAX_TEXT -> return "This text is too long. Send it as a file."
        else -> onText(text)
    }
    Toast.makeText(context, "Sent", Toast.LENGTH_SHORT).show()
    return null
}

/** The laptop accepts messages up to 256 KB. */
private const val MAX_TEXT = 200_000
