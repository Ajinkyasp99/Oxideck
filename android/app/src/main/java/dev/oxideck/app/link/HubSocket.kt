package dev.oxideck.app.link

import android.annotation.SuppressLint
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ClosedReceiveChannelException
import kotlinx.coroutines.channels.trySendBlocking
import kotlinx.coroutines.delay
import kotlinx.coroutines.withTimeoutOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import okio.ByteString.Companion.toByteString
import java.io.Closeable
import java.io.IOException
import java.security.MessageDigest
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.concurrent.TimeUnit
import javax.net.ssl.SSLContext
import javax.net.ssl.X509TrustManager

/** The laptop refused this device. */
class DeniedException(val reason: DenyReason) : IOException("denied: $reason")

/** The laptop answered, but couldn't do it. The message is meant for the user. */
class HubException(message: String) : IOException(message)

sealed interface Incoming {
    data class Text(val message: FromHub) : Incoming
    data class Data(val bytes: ByteString) : Incoming
}

/** One encrypted connection to the laptop, already logged in. */
class HubSocket private constructor(
    private val socket: WebSocket,
    private val incoming: Channel<Incoming>,
) : Closeable {
    fun send(message: ToHub) {
        socket.send(HubJson.encodeToString(ToHub.serializer(), message))
    }

    /** Waits while too much is still on its way. */
    suspend fun sendData(bytes: ByteArray, size: Int) {
        while (socket.queueSize() > MAX_QUEUED) delay(5)
        if (!socket.send(bytes.toByteString(0, size))) throw IOException("the connection is closed")
    }

    /** Throws an [IOException] when the connection ends. */
    suspend fun receive(): Incoming = try {
        incoming.receive()
    } catch (_: ClosedReceiveChannelException) {
        throw IOException("the connection is closed")
    }

    /** The next text message. Turns the hub's error message into an exception. */
    suspend fun receiveMessage(): FromHub {
        val message = (receive() as? Incoming.Text)?.message ?: throw IOException("unexpected data")
        if (message is FromHub.Error) throw HubException(message.message)
        return message
    }

    suspend fun ask(message: ToHub): FromHub {
        send(message)
        return receiveMessage()
    }

    override fun close() {
        incoming.cancel()
        // cancel() instead of close(), because there is nobody to wait for.
        socket.cancel()
    }

    companion object {
        private const val MAX_QUEUED = 1024L * 1024
        private const val LOGIN_TIMEOUT_MS = 8_000L

        private val baseClient = OkHttpClient.Builder()
            .connectTimeout(3, TimeUnit.SECONDS)
            .readTimeout(0, TimeUnit.SECONDS)
            .pingInterval(30, TimeUnit.SECONDS)
            .build()

        /**
         * Connects and logs in. [login] gets the text to sign, and returns the first message.
         * The returned welcome says which device the laptop thinks this is.
         */
        suspend fun open(
            host: String,
            port: Int,
            hubId: String,
            login: (proof: String) -> ToHub,
        ): Pair<HubSocket, FromHub.Welcome> {
            // Small on purpose: reading stops while it is full, so big files don't fill the memory.
            val incoming = Channel<Incoming>(capacity = 32)
            val trust = OnlyThisLaptop(hubId)
            val tls = SSLContext.getInstance("TLS").apply { init(null, arrayOf(trust), null) }
            val client = baseClient.newBuilder()
                .sslSocketFactory(tls.socketFactory, trust)
                // The certificate itself is checked, so its name doesn't matter.
                .hostnameVerifier { _, _ -> true }
                .build()
            val request = Request.Builder().url("https://$host:$port/").build()
            val socket = HubSocket(client.newWebSocket(request, Listener(incoming)), incoming)
            try {
                val welcome = withTimeoutOrNull(LOGIN_TIMEOUT_MS) {
                    val hello = socket.receiveMessage() as? FromHub.Hello
                        ?: throw IOException("unexpected first message")
                    when (val reply = socket.ask(login("oxideck-login-v1:$hubId:${hello.nonce}"))) {
                        is FromHub.Welcome -> reply
                        is FromHub.Denied -> throw DeniedException(reply.reason)
                        else -> throw IOException("unexpected login answer")
                    }
                } ?: throw IOException("no answer")
                return socket to welcome
            } catch (error: Throwable) {
                socket.close()
                throw error
            }
        }
    }

    private class Listener(private val incoming: Channel<Incoming>) : WebSocketListener() {
        override fun onMessage(webSocket: WebSocket, text: String) {
            // A newer hub may send messages this app doesn't know.
            val message = runCatching { HubJson.decodeFromString(FromHub.serializer(), text) }
            message.onSuccess { incoming.trySendBlocking(Incoming.Text(it)) }
        }

        override fun onMessage(webSocket: WebSocket, bytes: ByteString) {
            incoming.trySendBlocking(Incoming.Data(bytes))
        }

        override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
            incoming.close()
            webSocket.close(code, null)
        }

        override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
            incoming.close()
        }
    }
}

/** Accepts only the certificate from the QR code, however it is signed. */
@SuppressLint("CustomX509TrustManager")
private class OnlyThisLaptop(private val hubId: String) : X509TrustManager {
    override fun checkServerTrusted(chain: Array<X509Certificate>, authType: String) {
        val found = MessageDigest.getInstance("SHA-256").digest(chain.first().encoded).toHexString()
        if (found != hubId) throw CertificateException("this is not the paired laptop")
    }

    override fun checkClientTrusted(chain: Array<X509Certificate>, authType: String) =
        throw CertificateException("not a server")

    override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
}
