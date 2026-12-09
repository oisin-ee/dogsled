package ee.dogsled.android

import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import app.LiveOperation
import app.LiveResult
import ee.dogsled.android.pairing.DirectOrigin
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString

private const val DIAL_MS = 10_000L
private const val FIRST_TEXT_MS = 10_000L
private const val CLOSE_WAIT_MS = 2_000L
private const val RETRY_MS = 2_000L

/** The main looper owns streams, ordered writes, deadlines and all deliveries into the bridge. */
internal class LiveTransport(
    private val origin: DirectOrigin?,
    private val client: OkHttpClient,
    private val deliver: (UInt, LiveResult) -> Unit,
    private val acknowledge: (UInt, LiveResult) -> Unit,
) {
    private val main = Handler(Looper.getMainLooper())
    private val streams = mutableMapOf<ULong, Stream>()
    private var lastSocket = 0uL

    private inner class Stream(
        val open: UInt,
        val url: String,
    ) {
        var attempt: Attempt? = null
        val retry = Deadline(main) { dial(this) }

        fun retire() {
            retry.cancel()
            attempt?.retire()
        }
    }

    fun perform(
        effectId: UInt,
        op: LiveOperation,
    ) {
        when (op) {
            is LiveOperation.Open -> {
                val stream = Stream(effectId, op.url)
                streams.put(op.id, stream)?.retire()
                dial(stream)
            }
            is LiveOperation.Write -> {
                streams[op.id]?.attempt?.takeIf { it.number == op.socket }?.write(op.frames)
                acknowledge(effectId, LiveResult.Sent)
            }
            is LiveOperation.Reconnect -> {
                streams[op.id]?.let { stream ->
                    stream.attempt?.takeIf { it.number == op.socket }?.retire()
                    stream.retry.arm(RETRY_MS)
                }
                acknowledge(effectId, LiveResult.Sent)
            }
            is LiveOperation.Close -> {
                streams.remove(op.id)?.retire()
                acknowledge(effectId, LiveResult.Closed)
            }
        }
    }

    private fun dial(stream: Stream) {
        stream.attempt?.retire()
        val attempt = Attempt(stream, ++lastSocket)
        stream.attempt = attempt
        attempt.connect()
    }

    private inner class Attempt(
        private val stream: Stream,
        val number: ULong,
    ) : WebSocketListener() {
        private var ws: WebSocket? = null
        private var opened = false
        private var awaitingText = true
        private var closing = false
        private var peerCode: UShort? = null
        val deadline = Deadline(main) { disconnect() }

        fun connect() {
            if (origin?.allowsLive(stream.url) != true) {
                post { disconnect() }
                return
            }
            ws = client.newWebSocket(Request.Builder().url(stream.url).build(), this)
            deadline.arm(DIAL_MS)
        }

        private fun post(action: () -> Unit) {
            main.postAtTime({ if (stream.attempt === this) action() }, this, SystemClock.uptimeMillis())
        }

        override fun onOpen(
            webSocket: WebSocket,
            response: Response,
        ) = post {
            opened = true
            deadline.arm(FIRST_TEXT_MS)
            deliver(stream.open, LiveResult.Opened(number))
        }

        override fun onMessage(
            webSocket: WebSocket,
            text: String,
        ) = post {
            if (awaitingText && !closing) deadline.cancel()
            awaitingText = false
            deliver(stream.open, LiveResult.Text(number, text))
        }

        override fun onMessage(
            webSocket: WebSocket,
            bytes: ByteString,
        ) = post {
            retire()
            deliver(stream.open, LiveResult.InvalidReply(number))
        }

        override fun onClosing(
            webSocket: WebSocket,
            code: Int,
            reason: String,
        ) = post {
            // Preserve a peer close (including 4401 vs 4403) even if the closing handshake fails.
            peerCode = receivedCode(code)
            closing = true
            deadline.arm(CLOSE_WAIT_MS)
            webSocket.close(1000, null)
        }

        override fun onClosed(
            webSocket: WebSocket,
            code: Int,
            reason: String,
        ) = post {
            peerCode = receivedCode(code)
            disconnect()
        }

        override fun onFailure(
            webSocket: WebSocket,
            t: Throwable,
            response: Response?,
        ) = post { disconnect() }

        fun write(frames: List<String>) {
            if (closing) return
            // OkHttp's writer queues in send order on this socket only. Never replay a failed frame.
            if (!opened || frames.any { ws?.send(it) != true }) {
                closing = true
                deadline.arm(CLOSE_WAIT_MS)
            }
        }

        private fun disconnect() {
            retire()
            deliver(stream.open, LiveResult.Disconnected(number, peerCode))
        }

        fun retire() {
            stream.attempt = null
            deadline.cancel()
            main.removeCallbacksAndMessages(this)
            ws?.cancel()
        }
    }

    fun resume() {
        streams.values.toList().forEach {
            it.retry.check()
            it.attempt?.deadline?.check()
        }
    }

    fun retire() {
        streams.values.forEach { it.retire() }
        streams.clear()
    }
}

private fun receivedCode(code: Int): UShort? = code.takeUnless { it == 1005 || it == 1006 || it == 1015 }?.toUShort()

/** Handler delays pause during deep sleep. Recheck elapsed time on resume. */
private class Deadline(
    private val main: Handler,
    private val expired: () -> Unit,
) {
    private var due: Long? = null
    private val callback = Runnable { check() }

    fun arm(ms: Long) {
        cancel()
        due = SystemClock.elapsedRealtime() + ms
        main.postDelayed(callback, ms)
    }

    fun check() {
        val at = due ?: return
        if (SystemClock.elapsedRealtime() >= at) {
            cancel()
            expired()
        }
    }

    fun cancel() {
        main.removeCallbacks(callback)
        due = null
    }
}
