package dev.oxideck.app.files

import android.content.ContentResolver
import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.net.Uri
import android.provider.MediaStore
import android.provider.OpenableColumns
import dev.oxideck.app.link.FromHub
import dev.oxideck.app.link.HubSocket
import dev.oxideck.app.link.Incoming
import dev.oxideck.app.link.Laptop
import dev.oxideck.app.link.ShelfItem
import dev.oxideck.app.link.ToHub
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.security.MessageDigest
import java.util.concurrent.atomic.AtomicLong

data class Transfer(
    val id: Long,
    val name: String,
    val toLaptop: Boolean,
    val state: State = State.Running(0f),
) {
    sealed interface State {
        data class Running(val progress: Float) : State

        /** The laptop already has a file with this name. */
        data class AskReplace(val answer: CompletableDeferred<Boolean>) : State
        data object Done : State
        data class Failed(val message: String) : State
    }
}

/** File copies in both directions. They go on when the user leaves the files screen. */
class Transfers(
    private val context: Context,
    private val laptop: Laptop,
    private val scope: CoroutineScope,
) {
    private val _list = MutableStateFlow<List<Transfer>>(emptyList())
    val list: StateFlow<List<Transfer>> = _list.asStateFlow()
    private val nextId = AtomicLong()
    private val resolver: ContentResolver get() = context.contentResolver

    fun clearFinished() = _list.update { list ->
        list.filter { it.state is Transfer.State.Running || it.state is Transfer.State.AskReplace }
    }

    /** Saves a file from the laptop into this device's Downloads. */
    fun download(path: String): Job = save(ToHub.Download(path), path.substringAfterLast('/'))

    fun downloadFromShelf(item: ShelfItem): Job = save(ToHub.ShelfGet(item.id), item.name)

    private fun save(request: ToHub, name: String): Job = start(safeName(name), toLaptop = false) { transfer ->
        val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, transfer.name)
            put(MediaStore.Downloads.IS_PENDING, 1)
        }
        val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
            ?: throw IOException("Downloads can't be written to")
        try {
            (resolver.openOutputStream(uri) ?: throw IOException("Downloads can't be written to"))
                .use { receive(request, it, transfer) }
            resolver.update(uri, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
        } catch (error: Throwable) {
            resolver.delete(uri, null, null)
            throw error
        }
    }

    /** Copies a file into the app's cache, for opening it. The cache only keeps the newest one. */
    fun open(path: String, onReady: (File) -> Unit): Job =
        openWith(ToHub.Download(path), path.substringAfterLast('/'), onReady)

    fun openFromShelf(item: ShelfItem, onReady: (File) -> Unit): Job =
        openWith(ToHub.ShelfGet(item.id), item.name, onReady)

    private fun openWith(request: ToHub, name: String, onReady: (File) -> Unit): Job =
        start(safeName(name), toLaptop = false) { transfer ->
            val folder = File(context.cacheDir, "opened")
            folder.deleteRecursively()
            folder.mkdirs()
            val file = File(folder, transfer.name)
            file.outputStream().use { receive(request, it, transfer) }
            launch(Dispatchers.Main) { onReady(file) }
        }

    fun upload(uri: Uri, folder: String): Job {
        return start(nameOf(uri), toLaptop = true) { transfer ->
            if (!send(uri, folder, transfer, replace = false)) {
                val answer = CompletableDeferred<Boolean>()
                setState(transfer, Transfer.State.AskReplace(answer))
                if (!answer.await()) throw IOException("not replaced")
                send(uri, folder, transfer, replace = true)
            }
        }
    }

    /** Puts a file on the shelf, and hands it to an agent if there is a [session]. */
    fun uploadToShelf(uri: Uri, session: String? = null, message: String = ""): Job {
        return start(nameOf(uri), toLaptop = true) { transfer ->
            val size = sizeOf(uri)
            val added = laptop.openConnection().use { socket ->
                if (socket.ask(ToHub.ShelfAdd(transfer.name, size)) != FromHub.UploadReady) {
                    throw IOException("unexpected answer")
                }
                val hash = MessageDigest.getInstance("SHA-256")
                sendContent(socket, uri, size, hash, transfer)
                val added = socket.receiveMessage() as? FromHub.ShelfAdded
                    ?: throw IOException("unexpected answer")
                added.also { checkHash(hash, it.sha256) }
            }
            if (session != null) laptop.ask(ToHub.ShelfToSession(added.id, session, message))
        }
    }

    private fun start(
        name: String,
        toLaptop: Boolean,
        copy: suspend CoroutineScope.(Transfer) -> Unit,
    ): Job {
        val transfer = Transfer(nextId.incrementAndGet(), name, toLaptop)
        _list.update { it + transfer }
        return scope.launch(Dispatchers.IO) {
            try {
                copy(transfer)
                setState(transfer, Transfer.State.Done)
            } catch (error: IOException) {
                setState(transfer, Transfer.State.Failed(error.message ?: "failed"))
            }
        }
    }

    private fun setState(transfer: Transfer, state: Transfer.State) = _list.update { list ->
        list.map { if (it.id == transfer.id) it.copy(state = state) else it }
    }

    private fun setProgress(transfer: Transfer, done: Long, total: Long) {
        val progress = if (total == 0L) 1f else done.toFloat() / total
        setState(transfer, Transfer.State.Running(progress))
    }

    private suspend fun receive(request: ToHub, output: OutputStream, transfer: Transfer) {
        laptop.openConnection().use { socket ->
            val started = socket.ask(request) as? FromHub.DownloadStarted
                ?: throw IOException("unexpected answer")
            val hash = MessageDigest.getInstance("SHA-256")
            var done = 0L
            while (true) {
                when (val next = socket.receive()) {
                    is Incoming.Data -> {
                        val bytes = next.bytes.toByteArray()
                        output.write(bytes)
                        hash.update(bytes)
                        done += bytes.size
                        setProgress(transfer, done, started.size)
                    }
                    is Incoming.Text -> {
                        val finished = next.message as? FromHub.DownloadFinished
                            ?: throw IOException((next.message as? FromHub.Error)?.message ?: "cut off")
                        checkHash(hash, finished.sha256)
                        return
                    }
                }
            }
        }
    }

    /** False if the laptop already has a file with this name. */
    private suspend fun send(uri: Uri, folder: String, transfer: Transfer, replace: Boolean): Boolean {
        val size = sizeOf(uri)
        laptop.openConnection().use { socket ->
            when (socket.ask(ToHub.Upload(folder, transfer.name, size, replace))) {
                FromHub.UploadReady -> Unit
                FromHub.FileExists -> return false
                else -> throw IOException("unexpected answer")
            }
            val hash = MessageDigest.getInstance("SHA-256")
            sendContent(socket, uri, size, hash, transfer)
            return when (val reply = socket.receiveMessage()) {
                is FromHub.Uploaded -> true.also { checkHash(hash, reply.sha256) }
                FromHub.FileExists -> false
                else -> throw IOException("unexpected answer")
            }
        }
    }

    private suspend fun sendContent(
        socket: HubSocket,
        uri: Uri,
        size: Long,
        hash: MessageDigest,
        transfer: Transfer,
    ) {
        val buffer = ByteArray(64 * 1024)
        var done = 0L
        openShared(uri).use { input ->
            while (true) {
                val count = input.read(buffer)
                if (count < 0) break
                socket.sendData(buffer, count)
                hash.update(buffer, 0, count)
                done += count
                setProgress(transfer, done, size)
            }
        }
        if (done != size) throw IOException("the file changed while it was being sent")
    }

    private fun checkHash(hash: MessageDigest, expected: String) {
        if (hash.digest().toHexString() != expected) throw IOException("the copy is damaged")
    }

    private fun nameOf(uri: Uri): String =
        safeName(ask(uri, OpenableColumns.DISPLAY_NAME) { getString(it) } ?: uri.lastPathSegment)

    /** Counts the bytes if the other app doesn't say how many there are. */
    private fun sizeOf(uri: Uri): Long = ask(uri, OpenableColumns.SIZE) { getLong(it) } ?: openShared(uri).use { input ->
        val buffer = ByteArray(64 * 1024)
        generateSequence { input.read(buffer).takeIf { it >= 0 } }.sumOf { it.toLong() }
    }

    private fun <T> ask(uri: Uri, column: String, read: Cursor.(Int) -> T): T? = try {
        resolver.query(uri, arrayOf(column), null, null, null)?.use { row ->
            val index = row.getColumnIndex(column)
            if (index >= 0 && row.moveToFirst() && !row.isNull(index)) row.read(index) else null
        }
    } catch (_: RuntimeException) {
        null // whatever went wrong in the other app; opening the file then tells the user
    }

    /** The file may be gone by now, or the other app may not let this one read it. */
    private fun openShared(uri: Uri): InputStream = try {
        resolver.openInputStream(uri)
    } catch (_: IOException) {
        null
    } catch (_: RuntimeException) {
        null
    } ?: throw IOException("this file can't be opened")
}

/** Other apps choose this name, and the laptop refuses slashes and hidden files. */
internal fun safeName(name: String?): String =
    name.orEmpty().substringAfterLast('/').trimStart('.').ifBlank { "file" }
