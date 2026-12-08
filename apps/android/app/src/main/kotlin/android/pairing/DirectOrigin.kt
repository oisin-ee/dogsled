package ee.dogsled.android.pairing

import java.net.URI
import java.net.URISyntaxException

/** Only release configuration can create an origin. Never derive one from a scan. */
internal class DirectOrigin private constructor(
    private val authority: String,
) {
    val apiUrl = "http://$authority"
    private val pairPrefix = "$apiUrl/#pair="

    fun credential(link: String): String? {
        if (!link.startsWith(pairPrefix)) return null
        return link.substring(pairPrefix.length).takeIf { TOKEN.matches(it) }
    }

    fun allowsHttp(url: String): Boolean {
        val uri =
            try {
                URI(url)
            } catch (_: URISyntaxException) {
                return false
            }
        // The core's HTTP URL serializer can elide the default port.
        val matchesAuthority = uri.rawAuthority == authority || "${uri.rawAuthority}:80" == authority
        return uri.scheme == "http" && matchesAuthority && uri.rawUserInfo == null && uri.rawFragment == null
    }

    fun allowsLive(url: String): Boolean = url == "ws://$authority/api/live"

    companion object {
        private val TOKEN = Regex("[A-Za-z0-9_-]+")
        private val ORIGIN = Regex("http://([0-9.]+):([0-9]+)/?")

        fun configured(value: String): DirectOrigin? {
            val (host, port) = ORIGIN.matchEntire(value)?.destructured ?: return null
            val octets = host.split('.')
            if (octets.size != 4 || octets.any { !canonicalNumber(it, 0..255) } || !canonicalNumber(port, 1..65535)) return null
            return DirectOrigin("$host:$port")
        }

        private fun canonicalNumber(
            text: String,
            range: IntRange,
        ): Boolean = text.toIntOrNull()?.let { it in range && it.toString() == text } == true
    }
}
