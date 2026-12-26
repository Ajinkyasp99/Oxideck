package dev.oxideck.app.link

import android.content.Context
import android.content.res.Resources
import android.os.Build
import android.provider.Settings
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.io.IOException

sealed interface LinkState {
    data object NotPaired : LinkState

    /** Was paired, but someone removed this device on the laptop. */
    data object Removed : LinkState
    data object Connecting : LinkState
    data class Connected(val status: FromHub.Status) : LinkState
    data object NoWifi : LinkState
    data object LaptopNotFound : LinkState
}

/** The connection to the paired laptop. There is one for the whole app. */
class Laptop(private val context: Context, scope: CoroutineScope) {
    private val store = LaptopStore(context)
    private val _saved = MutableStateFlow(store.load())
    val saved: StateFlow<SavedLaptop?> = _saved.asStateFlow()

    private val _state = MutableStateFlow(
        if (_saved.value == null) LinkState.NotPaired else LinkState.Connecting,
    )
    val state: StateFlow<LinkState> = _state.asStateFlow()

    private val _tasks = MutableStateFlow<List<Task>>(emptyList())
    val tasks: StateFlow<List<Task>> = _tasks.asStateFlow()

    private val _sessions = MutableStateFlow<List<Session>>(emptyList())
    val sessions: StateFlow<List<Session>> = _sessions.asStateFlow()

    private val _shelf = MutableStateFlow<List<ShelfItem>>(emptyList())
    val shelf: StateFlow<List<ShelfItem>> = _shelf.asStateFlow()

    /** The main connection. Null while there is none. */
    @Volatile
    private var main: Main? = null
    private val oneQuestionAtATime = Mutex()

    private class Main(val socket: HubSocket) {
        val answers = Channel<FromHub>(Channel.UNLIMITED)
    }

    /** Raised by "Try again". */
    private val retries = MutableStateFlow(0)

    init {
        scope.launch(Dispatchers.IO) {
            // A new laptop, a new network or "Try again" starts over at once.
            combine(
                // Every pairing gives a new device id.
                saved.map { it?.deviceId }.distinctUntilChanged(),
                localNetwork(context),
                retries,
            ) { deviceId, network, _ -> Pair(deviceId != null, network != null) }
                .collectLatest { (paired, network) ->
                    when {
                        !paired -> Unit // whoever changed it also set the state
                        !network -> {
                            // The first value after a start is always "none", so wait a moment.
                            delay(NETWORK_GRACE_MS)
                            _state.value = LinkState.NoWifi
                        }
                        else -> stayConnected()
                    }
                }
        }
    }

    fun retry() {
        retries.value++
    }

    /** Throws [DeniedException] for a bad code and [IOException] if the laptop can't be reached. */
    suspend fun pair(link: PairingLink) {
        val (socket, address, welcome) = connectToAny(link.hosts.map { Address(it, link.port) }, link.hubId) {
            ToHub.Pair(
                code = link.code,
                name = deviceName(),
                kind = deviceKind(),
                publicKey = DeviceKey.publicKey(),
                signature = DeviceKey.sign(it),
            )
        }
        socket.close()
        val laptop = SavedLaptop(
            name = welcome.laptop,
            hubId = link.hubId,
            deviceId = welcome.deviceId,
            hosts = link.hosts,
            port = link.port,
        ).withWorkingAddress(address.host, address.port)
        _state.value = LinkState.Connecting
        update(laptop)
    }

    /** Forgets the laptop on this device. */
    fun forget() {
        update(null)
        _state.value = LinkState.NotPaired
    }

    /** A separate connection, for the screen or a file. */
    suspend fun openConnection(): HubSocket {
        val laptop = saved.value ?: throw IOException("not paired")
        return HubSocket.open(laptop.hosts.first(), laptop.port, laptop.hubId, authFor(laptop)).first
    }

    /** Asks on the main connection. */
    suspend fun ask(message: ToHub): FromHub {
        val main = main ?: throw IOException("the laptop is not connected")
        val answer = oneQuestionAtATime.withLock {
            // Finishing even when the caller gives up keeps answers and questions in step.
            withContext(NonCancellable) {
                main.socket.send(message)
                withTimeoutOrNull(ANSWER_TIMEOUT_MS) { main.answers.receiveCatching().getOrNull() }
            }
        }
        if (answer == null) {
            // A late answer would be taken for the next one.
            main.socket.close()
            throw IOException("the laptop did not answer")
        }
        if (answer is FromHub.Error) throw HubException(answer.message)
        return answer
    }

    private suspend fun stayConnected() {
        var failures = 0
        while (true) {
            val laptop = saved.value ?: return
            try {
                if (failures == 0) _state.value = LinkState.Connecting
                val (socket, address, _) = connect(laptop)
                failures = 0
                update(laptop.withWorkingAddress(address.host, address.port))
                socket.use { follow(it) }
            } catch (error: CancellationException) {
                throw error
            } catch (error: DeniedException) {
                update(null)
                _state.value = LinkState.Removed
                return
            } catch (_: IOException) {
                failures++
            }
            if (failures > 1) _state.value = LinkState.LaptopNotFound
            delay(RETRY_DELAYS_MS[failures.coerceAtMost(RETRY_DELAYS_MS.lastIndex)])
        }
    }

    /** Hands out answers and keeps the status fresh until the connection ends. */
    private suspend fun follow(socket: HubSocket): Unit = coroutineScope {
        val current = Main(socket)
        main = current
        try {
            launch {
                while (true) {
                    (ask(ToHub.GetStatus) as? FromHub.Status)?.let { _state.value = LinkState.Connected(it) }
                    delay(STATUS_EVERY_MS)
                }
            }
            socket.send(ToHub.Follow)
            while (true) {
                when (val message = (socket.receive() as? Incoming.Text)?.message) {
                    null -> Unit
                    is FromHub.Tasks -> _tasks.value = message.tasks
                    is FromHub.Sessions -> _sessions.value = message.sessions
                    is FromHub.Shelf -> _shelf.value = message.items
                    else -> current.answers.send(message)
                }
            }
        } finally {
            main = null
            current.answers.close()
        }
    }

    /** Tries the known addresses first, then asks the network where the laptop is now. */
    private suspend fun connect(laptop: SavedLaptop): Triple<HubSocket, Address, FromHub.Welcome> {
        val known = laptop.hosts.map { Address(it, laptop.port) }
        return try {
            connectToAny(known, laptop.hubId, authFor(laptop))
        } catch (error: DeniedException) {
            throw error
        } catch (_: IOException) {
            val found = withTimeoutOrNull(SEARCH_MS) { findLaptop(context, laptop.hubId).first { it !in known } }
                ?: throw IOException("not found")
            connectToAny(listOf(found), laptop.hubId, authFor(laptop))
        }
    }

    private suspend fun connectToAny(
        addresses: List<Address>,
        hubId: String,
        login: (String) -> ToHub,
    ): Triple<HubSocket, Address, FromHub.Welcome> {
        for (address in addresses) {
            try {
                val (socket, welcome) = HubSocket.open(address.host, address.port, hubId, login)
                return Triple(socket, address, welcome)
            } catch (error: DeniedException) {
                throw error
            } catch (_: IOException) {
                continue
            }
        }
        throw IOException("no address works")
    }

    private fun authFor(laptop: SavedLaptop) = { proof: String ->
        ToHub.Auth(laptop.deviceId, DeviceKey.sign(proof))
    }

    private fun update(laptop: SavedLaptop?) {
        store.save(laptop)
        _saved.value = laptop
        if (laptop == null) {
            _tasks.value = emptyList()
            _sessions.value = emptyList()
            _shelf.value = emptyList()
        }
    }

    private fun deviceName(): String =
        Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME) ?: Build.MODEL

    private companion object {
        const val NETWORK_GRACE_MS = 1_500L
        const val ANSWER_TIMEOUT_MS = 10_000L
        const val STATUS_EVERY_MS = 30_000L
        const val SEARCH_MS = 5_000L
        val RETRY_DELAYS_MS = longArrayOf(500, 1_000, 2_000, 5_000, 10_000, 20_000)
    }
}

/** Android's own line between phones and tablets. */
fun deviceKind(): DeviceKind =
    if (Resources.getSystem().configuration.smallestScreenWidthDp >= 600) DeviceKind.Tablet else DeviceKind.Phone
