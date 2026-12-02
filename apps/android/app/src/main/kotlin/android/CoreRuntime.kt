package ee.dogsled.android

import app.AuthOperation
import app.AuthResult
import app.Effect
import app.Event
import app.HttpError
import app.HttpHeader
import app.HttpRequest
import app.HttpResponse
import app.HttpResult
import app.Requests
import app.ViewModel
import com.novi.serde.Bytes
import ee.dogsled.core.CoreFfi
import io.github.jan.supabase.SupabaseClient
import io.github.jan.supabase.auth.auth
import io.github.jan.supabase.auth.providers.builtin.OTP
import io.github.jan.supabase.exceptions.RestException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import okhttp3.Call
import okhttp3.Callback
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import java.io.IOException
import kotlin.coroutines.resume

/** All bridge calls run on Main. Effects suspend without blocking the core. */
class CoreRuntime(
    private val supabase: SupabaseClient,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val ffi = CoreFfi()
    private val http = OkHttpClient()
    private val mutableView = MutableStateFlow(ViewModel.bincodeDeserialize(ffi.view()))
    private val mutableFailure = MutableStateFlow<String?>(null)
    val view = mutableView.asStateFlow()
    val failure = mutableFailure.asStateFlow()

    fun dispatch(event: Event) {
        scope.launch { bridge { ffi.update(event.bincodeSerialize()) } }
    }

    private fun bridge(call: () -> ByteArray) {
        try {
            Requests.bincodeDeserialize(call()).value.forEach { request ->
                when (val effect = request.effect) {
                    is Effect.Render -> mutableView.value = ViewModel.bincodeDeserialize(ffi.view())
                    is Effect.Auth ->
                        scope.launch {
                            val result = auth(effect.value)
                            bridge { ffi.resolve(request.id, result.bincodeSerialize()) }
                        }
                    is Effect.Http ->
                        scope.launch {
                            val result = send(effect.value)
                            bridge { ffi.resolve(request.id, result.bincodeSerialize()) }
                        }
                }
            }
        } catch (failure: Exception) {
            mutableFailure.value = "The core bridge failed: ${failure::class.simpleName}."
        }
    }

    private suspend fun auth(operation: AuthOperation): AuthResult =
        try {
            when (operation) {
                is AuthOperation.SendMagicLink ->
                    supabase.auth.signInWith(OTP, redirectUrl = "dogsled://auth/callback") {
                        email = operation.email
                    }
                is AuthOperation.SignOut -> supabase.auth.signOut()
            }
            AuthResult.Ok
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: RestException) {
            AuthResult.Err(failure.error)
        } catch (failure: Exception) {
            AuthResult.Err("Authentication failed (${failure::class.simpleName}). Try again.")
        }

    /** Preserve the core's method, body, headers, status, and response bytes. */
    private suspend fun send(request: HttpRequest): HttpResult =
        try {
            val body = request.body.content.takeIf { it.isNotEmpty() || request.method in setOf("POST", "PUT", "PATCH") }
            val call =
                http.newCall(
                    Request
                        .Builder()
                        .url(request.url)
                        .apply { request.headers.forEach { addHeader(it.name, it.value) } }
                        .method(request.method, body?.toRequestBody())
                        .build(),
                )
            call.await().use { response ->
                val bytes = withContext(Dispatchers.IO) { response.body.bytes() }
                HttpResult.Ok(
                    HttpResponse(
                        response.code.toUShort(),
                        response.headers.map { (name, value) ->
                            HttpHeader(name, value)
                        },
                        Bytes(bytes),
                    ),
                )
            }
        } catch (failure: IllegalArgumentException) {
            HttpResult.Err(HttpError.Url("Invalid HTTP request."))
        } catch (failure: IOException) {
            HttpResult.Err(HttpError.Io("The HTTP request failed."))
        }

    fun close() {
        scope.cancel()
        ffi.close()
        http.dispatcher.executorService.shutdown()
        http.connectionPool.evictAll()
    }
}

private suspend fun Call.await(): Response =
    suspendCancellableCoroutine { continuation ->
        continuation.invokeOnCancellation { cancel() }
        enqueue(
            object : Callback {
                override fun onResponse(
                    call: Call,
                    response: Response,
                ) {
                    continuation.resume(response) { _, value, _ -> value.close() }
                }

                override fun onFailure(
                    call: Call,
                    e: IOException,
                ) {
                    continuation.resumeWith(Result.failure(e))
                }
            },
        )
    }
