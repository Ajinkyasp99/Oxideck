package dev.oxideck.app.screen

import android.media.MediaCodec
import android.media.MediaCodecInfo.CodecCapabilities
import android.media.MediaFormat
import android.view.Surface
import dev.oxideck.app.link.FromHub
import dev.oxideck.app.link.HubSocket
import dev.oxideck.app.link.Incoming
import dev.oxideck.app.link.ScreenEnd
import dev.oxideck.app.link.ToHub
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import java.io.IOException
import java.nio.ByteBuffer
import java.util.concurrent.atomic.AtomicInteger
import kotlin.coroutines.coroutineContext

/** The laptop stopped the picture. */
class ScreenEndedException(val reason: ScreenEnd) : IOException("ended: $reason")

/**
 * Shows the laptop's pictures on [surface] until the connection ends, which throws an
 * [IOException]. Every shown picture is reported back, which is what keeps the delay short.
 */
suspend fun playScreen(
    socket: HubSocket,
    surface: Surface,
    onSize: (width: Int, height: Int) -> Unit,
    onTextField: (focused: Boolean) -> Unit,
): Unit = withContext(Dispatchers.IO) {
    var size = FromHub.ScreenStarted(0, 0)
    var decoder: Decoder? = null
    try {
        while (true) {
            when (val next = socket.receive()) {
                is Incoming.Text -> when (val message = next.message) {
                    is FromHub.ScreenStarted -> {
                        decoder?.stop()
                        decoder = null
                        size = message
                        onSize(message.width, message.height)
                    }
                    is FromHub.TextField -> onTextField(message.focused)
                    is FromHub.ScreenEnded -> throw ScreenEndedException(message.reason)
                    else -> Unit
                }
                is Incoming.Data -> {
                    val current = decoder ?: Decoder(size, surface) { socket.send(ToHub.Shown) }
                        .also { decoder = it }
                    // The first byte says whether this is a key frame. The decoder finds out itself.
                    current.decode(next.bytes.asByteBuffer().apply { position(1) })
                }
            }
        }
    } finally {
        decoder?.stop()
    }
}

private class Decoder(size: FromHub.ScreenStarted, surface: Surface, private val onShown: () -> Unit) {
    private val codec = MediaCodec.createDecoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)

    /** Frames put in and not reported as shown yet. */
    private val waiting = AtomicInteger()

    @Volatile
    private var running = true
    private val output = Thread(::showFrames, "screen-output")

    init {
        val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, size.width, size.height)
        format.setInteger(MediaFormat.KEY_PRIORITY, 0)
        val abilities = codec.codecInfo.getCapabilitiesForType(MediaFormat.MIMETYPE_VIDEO_AVC)
        if (abilities.isFeatureSupported(CodecCapabilities.FEATURE_LowLatency)) {
            format.setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
        }
        try {
            codec.configure(format, surface, null, 0)
            codec.start()
        } catch (error: RuntimeException) {
            codec.release()
            throw IOException("this device can't show the picture", error)
        }
        output.start()
    }

    suspend fun decode(frame: ByteBuffer) {
        while (true) {
            coroutineContext.ensureActive()
            try {
                val index = codec.dequeueInputBuffer(WAIT_US)
                if (index < 0) continue
                val size = frame.remaining()
                codec.getInputBuffer(index)!!.put(frame)
                waiting.incrementAndGet()
                codec.queueInputBuffer(index, 0, size, System.nanoTime() / 1000, 0)
                return
            } catch (error: IllegalStateException) {
                throw IOException("the picture broke", error)
            }
        }
    }

    private fun showFrames() {
        val info = MediaCodec.BufferInfo()
        try {
            while (running) {
                val index = codec.dequeueOutputBuffer(info, WAIT_US)
                if (index >= 0) {
                    codec.releaseOutputBuffer(index, true)
                    report()
                } else if (index == MediaCodec.INFO_TRY_AGAIN_LATER && waiting.get() > 0) {
                    // Some decoders hold frames back until more arrive, so waiting longer would
                    // stop the picture for good.
                    report()
                }
            }
        } catch (_: IllegalStateException) {
            // Stopped, for example because the surface went away.
        }
    }

    private fun report() {
        if (waiting.getAndUpdate { maxOf(0, it - 1) } > 0) onShown()
    }

    fun stop() {
        running = false
        output.join()
        runCatching { codec.stop() }
        codec.release()
    }

    private companion object {
        const val WAIT_US = 100_000L
    }
}
