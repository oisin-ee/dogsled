package ee.dogsled.android

import app.HttpError
import app.HttpHeader
import app.HttpRequest
import app.HttpResponse
import app.HttpResult
import com.novi.serde.Bytes
import ee.dogsled.android.pairing.DirectOrigin
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull
import okhttp3.Call
import okhttp3.Callback
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import java.io.IOException
import java.io.InterruptedIOException
import java.net.Proxy
import java.util.concurrent.TimeUnit
import kotlin.coroutines.resume

private const val EXCHANGE_MS = 30_000L
private val responseHeaders = listOf("content-type", "x-observation-version", "x-observation-epoch", "x-observation-revision")

// Both HTTP and WS use this client. No logging interceptor, proxy, cookies or authenticator.
internal fun directClient(): OkHttpClient =
    OkHttpClient
        .Builder()
        .proxy(Proxy.NO_PROXY)
        .followRedirects(false)
        .followSslRedirects(false)
        .retryOnConnectionFailure(false)
        .callTimeout(EXCHANGE_MS, TimeUnit.MILLISECONDS)
        .addNetworkInterceptor { chain ->
            // OkHttp otherwise repeats a 503 with Retry-After: 0, even when connection retries are off.
            val response = chain.proceed(chain.request())
            if (response.code == 503) response.newBuilder().removeHeader("Retry-After").build() else response
        }.build()

internal suspend fun OkHttpClient.exchange(
    origin: DirectOrigin,
    request: HttpRequest,
): HttpResult {
    if (!origin.allowsHttp(request.url)) return HttpResult.Err(HttpError.Url("Unapproved endpoint."))
    val bytes = request.body.content
    val body = bytes.takeIf { it.isNotEmpty() || request.method in setOf("POST", "PUT", "PATCH") }?.toRequestBody()
    val call =
        try {
            newCall(
                Request
                    .Builder()
                    .url(request.url)
                    .apply { request.headers.forEach { addHeader(it.name, it.value) } }
                    .method(request.method, body)
                    .build(),
            )
        } catch (_: IllegalArgumentException) {
            return HttpResult.Err(HttpError.Url("Invalid request."))
        }
    // Include dispatcher queue time and reading the entire response, not just receipt of headers.
    return withTimeoutOrNull(EXCHANGE_MS) { call.readResponse() } ?: HttpResult.Err(HttpError.Timeout)
}

private suspend fun Call.readResponse(): HttpResult =
    suspendCancellableCoroutine { continuation ->
        continuation.invokeOnCancellation { cancel() }
        enqueue(
            object : Callback {
                override fun onResponse(
                    call: Call,
                    response: Response,
                ) {
                    val result =
                        try {
                            response.use {
                                HttpResult.Ok(
                                    HttpResponse(
                                        it.code.toUShort(),
                                        responseHeaders.mapNotNull { name -> it.header(name)?.let { value -> HttpHeader(name, value) } },
                                        Bytes(it.body.bytes()),
                                    ),
                                )
                            }
                        } catch (failure: IOException) {
                            transportFailure(failure)
                        }
                    continuation.resume(result)
                }

                override fun onFailure(
                    call: Call,
                    e: IOException,
                ) = continuation.resume(transportFailure(e))
            },
        )
    }

private fun transportFailure(error: IOException): HttpResult =
    HttpResult.Err(if (error is InterruptedIOException) HttpError.Timeout else HttpError.Io("Transport failed."))
