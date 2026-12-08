package ee.dogsled.android.pairing

import androidx.camera.core.CameraSelector
import androidx.camera.core.ExperimentalGetImage
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.mlkit.vision.barcode.BarcodeScannerOptions
import com.google.mlkit.vision.barcode.BarcodeScanning
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.common.InputImage

/** Mounted only after the owner asks to scan and grants CAMERA. No external scan intent. */
@androidx.annotation.OptIn(ExperimentalGetImage::class)
@Composable
internal fun PairScanner(
    modifier: Modifier,
    onCode: (String) -> Unit,
    onFailure: () -> Unit,
) {
    val context = LocalContext.current
    val lifecycle = LocalLifecycleOwner.current
    val previewView = remember(context) { PreviewView(context) }
    val code = rememberUpdatedState(onCode)
    val failure = rememberUpdatedState(onFailure)
    AndroidView(factory = { previewView }, modifier = modifier)
    DisposableEffect(previewView, lifecycle) {
        val executor = ContextCompat.getMainExecutor(context)
        val camera = ProcessCameraProvider.getInstance(context)
        val preview = Preview.Builder().build().apply { setSurfaceProvider(previewView.surfaceProvider) }
        val analysis = ImageAnalysis.Builder().setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST).build()
        val scanner = BarcodeScanning.getClient(BarcodeScannerOptions.Builder().setBarcodeFormats(Barcode.FORMAT_QR_CODE).build())
        var provider: ProcessCameraProvider? = null
        var active = true

        fun failed() {
            if (active) {
                active = false
                failure.value()
            }
        }
        analysis.setAnalyzer(executor) { frame ->
            val image = frame.image
            if (image == null || !active) {
                frame.close()
            } else {
                try {
                    scanner
                        .process(InputImage.fromMediaImage(image, frame.imageInfo.rotationDegrees))
                        .addOnCompleteListener(executor) { task ->
                            try {
                                if (!task.isSuccessful) {
                                    failed()
                                } else if (active) {
                                    task.result.firstNotNullOfOrNull { it.rawValue }?.let {
                                        active = false
                                        code.value(it)
                                    }
                                }
                            } finally {
                                frame.close()
                            }
                        }
                } catch (_: RuntimeException) {
                    frame.close()
                    failed()
                }
            }
        }
        camera.addListener({
            if (active) {
                try {
                    provider = camera.get().also { it.bindToLifecycle(lifecycle, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis) }
                } catch (_: Exception) {
                    failed()
                }
            }
        }, executor)
        onDispose {
            active = false
            analysis.clearAnalyzer()
            provider?.unbind(preview, analysis)
            scanner.close()
        }
    }
}
