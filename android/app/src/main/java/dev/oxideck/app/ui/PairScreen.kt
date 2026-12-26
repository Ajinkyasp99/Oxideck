package dev.oxideck.app.ui

import android.Manifest
import android.content.pm.PackageManager
import android.util.Size
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.camera.compose.CameraXViewfinder
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.SurfaceRequest
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.lifecycle.awaitInstance
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BinaryBitmap
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import dev.oxideck.app.app
import dev.oxideck.app.link.DeniedException
import dev.oxideck.app.link.PairingLink
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.launch
import java.io.IOException
import java.util.concurrent.Executors

@Composable
fun PairScreen(removed: Boolean) {
    val laptop = LocalContext.current.app.laptop
    val scope = rememberCoroutineScope()
    var busy by remember { mutableStateOf(false) }
    var problem by remember {
        mutableStateOf(if (removed) "This device was removed on the laptop. Scan a new code to use it again." else null)
    }

    fun pair(text: String) {
        if (busy) return
        val link = PairingLink.parse(text)
        if (link == null) {
            problem = "That isn't an OxiDeck code."
            return
        }
        busy = true
        problem = null
        scope.launch(Dispatchers.IO) {
            problem = try {
                laptop.pair(link)
                null
            } catch (_: DeniedException) {
                "This code is too old or already used. Press New code on the laptop."
            } catch (_: IOException) {
                "The laptop can't be reached. Check that both are on the same Wi-Fi."
            }
            busy = false
        }
    }

    Page("Pair with your laptop", onBack = null) {
        Column(
            Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(
                "On the laptop, open the OxiDeck menu in the top bar and choose Pair device. Then scan the code.",
                Modifier.widthIn(max = 480.dp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Box(
                Modifier.widthIn(max = 420.dp).fillMaxWidth().aspectRatio(1f).clip(RoundedCornerShape(20.dp))
                    .background(MaterialTheme.colorScheme.surfaceContainer),
                contentAlignment = Alignment.Center,
            ) {
                if (busy) CircularProgressIndicator() else Scanner(onCode = ::pair)
            }
            problem?.let { Text(it, color = MaterialTheme.colorScheme.primary, textAlign = TextAlign.Center) }
            TypedLink(enabled = !busy, onLink = ::pair)
        }
    }
}

/** For a device without a camera. */
@Composable
private fun TypedLink(enabled: Boolean, onLink: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    var text by remember { mutableStateOf("") }
    if (!open) {
        TextButton({ open = true }) { Text("Paste a pairing link instead") }
        return
    }
    OutlinedTextField(
        text,
        { text = it },
        Modifier.widthIn(max = 480.dp).fillMaxWidth(),
        label = { Text("Pairing link") },
        singleLine = true,
    )
    Button({ onLink(text) }, enabled = enabled && text.isNotBlank()) { Text("Pair") }
}

@Composable
private fun Scanner(onCode: (String) -> Unit) {
    val context = LocalContext.current
    var allowed by remember {
        mutableStateOf(context.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED)
    }
    val ask = rememberLauncherForActivityResult(RequestPermission()) { allowed = it }
    if (allowed) {
        CameraView(onCode)
    } else {
        Button({ ask.launch(Manifest.permission.CAMERA) }) { Text("Use the camera") }
    }
}

@Composable
private fun CameraView(onCode: (String) -> Unit) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    var request by remember { mutableStateOf<SurfaceRequest?>(null) }
    var failed by remember { mutableStateOf(false) }
    LaunchedEffect(owner) {
        val preview = Preview.Builder().build().apply { setSurfaceProvider { request = it } }
        val analysis = ImageAnalysis.Builder()
            .setResolutionSelector(
                ResolutionSelector.Builder()
                    .setResolutionStrategy(
                        ResolutionStrategy(Size(1280, 720), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER),
                    ).build(),
            ).build()
        val worker = Executors.newSingleThreadExecutor()
        val cameras = ProcessCameraProvider.awaitInstance(context)
        try {
            analysis.setAnalyzer(worker) { image -> image.use(::readCode)?.let { launch { onCode(it) } } }
            cameras.bindToLifecycle(owner, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis)
            awaitCancellation()
        } catch (_: IllegalArgumentException) {
            failed = true // no such camera
        } finally {
            cameras.unbind(preview, analysis)
            worker.shutdown()
        }
    }
    if (failed) Text("This device has no camera.") else request?.let { CameraXViewfinder(it, Modifier.fillMaxSize()) }
}

/** The text of the QR code in this picture, if there is one. */
private fun readCode(image: ImageProxy): String? {
    val plane = image.planes[0]
    val bytes = ByteArray(plane.buffer.remaining()).also(plane.buffer::get)
    val source = PlanarYUVLuminanceSource(
        bytes, plane.rowStride, image.height, 0, 0, image.width, image.height, false,
    )
    return try {
        QRCodeReader().decode(BinaryBitmap(HybridBinarizer(source))).text
    } catch (_: ReaderException) {
        null
    }
}
