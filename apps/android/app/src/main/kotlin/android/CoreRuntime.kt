package ee.dogsled.android

import androidx.annotation.MainThread
import app.Effect
import app.Event
import app.HomeEvent
import app.HttpError
import app.HttpRequest
import app.HttpResult
import app.LiveResult
import app.Requests
import app.ViewModel
import ee.dogsled.android.pairing.DirectOrigin
import ee.dogsled.android.pairing.PairStore
import ee.dogsled.core.CoreFfi
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal enum class LocalPair { LOADING, MISSING, STORED, STORAGE_FAILURE, CONFIGURATION_FAILURE }

/** All bridge calls run on Main. No credential, request, response or frame is copied into diagnostics. */
@MainThread
internal class CoreRuntime(
    private val origin: DirectOrigin?,
    private val store: PairStore,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private val ffi = CoreFfi()
    private val client = directClient()
    private val pending = mutableMapOf<UInt, Job>()
    private var storage: Job? = null
    private val live = LiveTransport(origin, client, ::deliver, ::resolveLive)
    private val mutableView = MutableStateFlow(ViewModel.bincodeDeserialize(ffi.view()))
    private val mutablePair = MutableStateFlow(LocalPair.LOADING)
    private val mutableFailure = MutableStateFlow(false)
    val view = mutableView.asStateFlow()
    val pair = mutablePair.asStateFlow()
    val failed = mutableFailure.asStateFlow()

    init {
        restore()
    }

    fun restore() = begin { store.restore(it) }

    fun acceptPair(link: String): Boolean {
        if (origin?.credential(link) == null) return false
        begin { store.save(it, link) }
        return true
    }

    fun forget() =
        begin {
            store.forget()
            null
        }

    /** Each storage operation starts a new identity. Only its displayed restore may receive the result. */
    private fun begin(read: (DirectOrigin) -> String?) {
        val approved = origin
        if (approved == null) {
            mutablePair.value = LocalPair.CONFIGURATION_FAILURE
            return
        }
        if (storage?.isActive == true) return
        mutablePair.value = LocalPair.LOADING
        dispatch(Event.Start(approved.apiUrl))
        val start = view.value.restore ?: return
        storage =
            scope.launch {
                val result =
                    withContext(Dispatchers.IO) {
                        try {
                            Result.success(read(approved))
                        } catch (failure: Exception) {
                            Result.failure(failure)
                        }
                    }
                if (view.value.restore != start) return@launch
                val credential = result.getOrNull()
                mutablePair.value =
                    when {
                        result.isFailure -> LocalPair.STORAGE_FAILURE
                        credential == null -> LocalPair.MISSING
                        else -> LocalPair.STORED
                    }
                dispatch(Event.Session(start, credential))
            }
    }

    fun dispatch(event: Event) = bridge { ffi.update(event.bincodeSerialize()) }

    fun resume() {
        clock()
        live.resume()
    }

    private fun clock() = dispatch(Event.Home(HomeEvent.Clock(System.currentTimeMillis().toULong())))

    private fun deliver(
        id: UInt,
        result: LiveResult,
    ) {
        clock()
        resolveLive(id, result)
    }

    private fun resolveLive(
        id: UInt,
        result: LiveResult,
    ) = bridge { ffi.resolve(id, result.bincodeSerialize()) }

    private fun bridge(call: () -> ByteArray) {
        if (failed.value) return
        try {
            val requests = Requests.bincodeDeserialize(call()).value
            if (requests.any { it.effect is Effect.Render }) {
                val next = ViewModel.bincodeDeserialize(ffi.view())
                if (view.value.identity != next.identity) retire()
                mutableView.value = next
            }
            for (request in requests) {
                when (val effect = request.effect) {
                    is Effect.Render -> Unit
                    is Effect.Http -> send(request.id, effect.value.value)
                    is Effect.Live -> live.perform(request.id, effect.value)
                }
            }
        } catch (_: Exception) {
            mutableFailure.value = true
            retire()
        }
    }

    private fun retire() {
        live.retire()
        val retired = pending.toMap()
        pending.clear()
        for ((id, job) in retired) {
            job.cancel()
            // Release the old one-shot bridge handle without delivering a late response.
            scope.launch { bridge { ffi.resolve(id, HttpResult.Err(HttpError.Io("Aborted.")).bincodeSerialize()) } }
        }
    }

    private fun send(
        id: UInt,
        request: HttpRequest,
    ) {
        val approved = checkNotNull(origin)
        val identity = view.value.identity
        pending[id] =
            scope.launch {
                val result = client.exchange(approved, request)
                if (identity == view.value.identity && pending.remove(id) != null) {
                    bridge { ffi.resolve(id, result.bincodeSerialize()) }
                }
            }
    }
}
