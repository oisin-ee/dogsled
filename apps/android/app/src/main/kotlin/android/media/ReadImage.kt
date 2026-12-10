package ee.dogsled.android.media

import java.io.ByteArrayOutputStream
import java.io.InputStream

private const val MAX_IMAGE_BYTES = 10 * 1024 * 1024

/** Read at most one byte past the core limit, so the core refuses an oversized image in its own words. */
@OptIn(ExperimentalUnsignedTypes::class)
internal fun InputStream.readImage(): List<UByte> {
    val result = ByteArrayOutputStream()
    val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
    while (result.size() <= MAX_IMAGE_BYTES) {
        val count = read(buffer, 0, minOf(buffer.size, MAX_IMAGE_BYTES + 1 - result.size()))
        if (count < 0) break
        result.write(buffer, 0, count)
    }
    return result.toByteArray().asUByteArray().asList()
}
