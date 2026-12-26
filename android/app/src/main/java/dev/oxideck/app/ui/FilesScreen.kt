package dev.oxideck.app.ui

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.text.format.DateUtils
import android.text.format.Formatter
import android.webkit.MimeTypeMap
import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenMultipleDocuments
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.oxideck.app.R
import dev.oxideck.app.app
import dev.oxideck.app.files.Transfer
import dev.oxideck.app.link.FileInfo
import dev.oxideck.app.link.FromHub
import dev.oxideck.app.link.LinkState
import dev.oxideck.app.link.ToHub
import java.io.File
import java.io.IOException

@Composable
fun FilesScreen() {
    val context = LocalContext.current
    val app = context.app
    val state by app.laptop.state.collectAsStateWithLifecycle()
    val connected = state is LinkState.Connected
    val transfers by app.transfers.list.collectAsStateWithLifecycle()
    val uploadsDone = transfers.count { it.toLaptop && it.state == Transfer.State.Done }

    var path by rememberSaveable { mutableStateOf("") }
    var files by remember { mutableStateOf<List<FileInfo>?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var picked by remember { mutableStateOf<FileInfo?>(null) }

    fun inside(name: String) = if (path.isEmpty()) name else "$path/$name"
    fun up() {
        path = path.substringBeforeLast('/', "")
    }

    LaunchedEffect(path, connected, uploadsDone) {
        if (!connected) return@LaunchedEffect
        try {
            files = (app.laptop.ask(ToHub.ListFiles(path)) as? FromHub.Files)?.files
            problem = null
        } catch (error: IOException) {
            files = null
            problem = error.message
        }
    }
    BackHandler(path.isNotEmpty(), ::up)
    val choose = rememberLauncherForActivityResult(OpenMultipleDocuments()) { uris ->
        uris.forEach { app.transfers.upload(it, path) }
    }

    Page(
        title = path.substringAfterLast('/').ifEmpty { "Files" },
        onBack = if (path.isEmpty()) null else ::up,
        actions = { TextButton({ choose.launch(arrayOf("*/*")) }, enabled = connected) { Text("Upload here") } },
    ) {
        problem?.let { Text(it, Modifier.padding(20.dp), color = MaterialTheme.colorScheme.primary) }
        if (files?.isEmpty() == true) {
            Text("This folder is empty.", Modifier.padding(20.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        LazyColumn(Modifier.weight(1f)) {
            items(files.orEmpty(), key = { it.name }) { file ->
                ListItem(
                    headlineContent = { Text(file.name, maxLines = 2, overflow = TextOverflow.Ellipsis) },
                    supportingContent = { Text(describe(context, file)) },
                    leadingContent = {
                        AppIcon(if (file.folder) R.drawable.ic_folder else R.drawable.ic_file, null)
                    },
                    modifier = Modifier.clickable {
                        if (file.folder) path = inside(file.name) else picked = file
                    },
                )
            }
        }
        TransferList(transfers, onClear = app.transfers::clearFinished)
    }

    picked?.let { file ->
        AlertDialog(
            onDismissRequest = { picked = null },
            title = { Text(file.name) },
            text = { Text(describe(context, file)) },
            confirmButton = {
                TextButton({
                    picked = null
                    app.transfers.open(inside(file.name)) { openFile(context, it) }
                }) { Text("Open") }
            },
            dismissButton = {
                TextButton({
                    picked = null
                    app.transfers.download(inside(file.name))
                }) { Text("Download") }
            },
        )
    }
}

@Composable
fun TransferList(transfers: List<Transfer>, onClear: () -> Unit) {
    if (transfers.isEmpty()) return
    Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 12.dp)) {
            transfers.takeLast(4).forEach { TransferRow(it) }
            TextButton(onClear, Modifier.align(Alignment.End)) { Text("Clear finished") }
        }
    }
}

@Composable
fun TransferRow(transfer: Transfer) {
    val direction = if (transfer.toLaptop) "To laptop" else "From laptop"
    Column(Modifier.padding(vertical = 6.dp)) {
        Text(transfer.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
        when (val state = transfer.state) {
            is Transfer.State.Running -> LinearProgressIndicator(
                progress = { state.progress },
                Modifier.fillMaxWidth().padding(top = 6.dp),
            )
            is Transfer.State.AskReplace -> Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Already on the laptop.", Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
                TextButton({ state.answer.complete(false) }) { Text("Keep") }
                TextButton({ state.answer.complete(true) }) { Text("Replace") }
            }
            Transfer.State.Done -> Quiet("$direction · Done")
            is Transfer.State.Failed -> Quiet("$direction · Failed: ${state.message}")
        }
    }
}

private fun describe(context: Context, file: FileInfo): String {
    val date = DateUtils.formatDateTime(
        context,
        file.modified * 1000,
        DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_MONTH,
    )
    return if (file.folder) date else "${Formatter.formatShortFileSize(context, file.size)} · $date"
}

fun openFile(context: Context, file: File) {
    val uri = FileProvider.getUriForFile(context, "dev.oxideck.app.files", file)
    val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "*/*"
    val intent = Intent(Intent.ACTION_VIEW).setDataAndType(uri, type)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    try {
        context.startActivity(intent)
    } catch (_: ActivityNotFoundException) {
        Toast.makeText(context, "No app here can open this file.", Toast.LENGTH_LONG).show()
    }
}
