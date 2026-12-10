package ee.dogsled.android.pairing

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.io.IOException
import java.nio.file.Files
import java.nio.file.NoSuchFileException
import java.nio.file.StandardCopyOption.ATOMIC_MOVE
import java.nio.file.StandardCopyOption.REPLACE_EXISTING
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** Accessed only from the runtime's serialized storage job. No token in preferences, backups or logs. */
internal class PairStore(
    context: Context,
) {
    private val directory = context.noBackupFilesDir.toPath()
    private val record = directory.resolve("device-pair")
    private val pending = directory.resolve("device-pair.pending")

    fun restore(origin: DirectOrigin): String? {
        val bytes =
            try {
                Files.readAllBytes(record)
            } catch (_: NoSuchFileException) {
                return null
            }
        if (bytes.size < NONCE_BYTES + TAG_BITS / 8) throw IOException("Invalid pair record.")
        val key = existingKey() ?: throw IOException("Pair key is missing.")
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(TAG_BITS, bytes, 0, NONCE_BYTES))
        val link = cipher.doFinal(bytes, NONCE_BYTES, bytes.size - NONCE_BYTES).decodeToString()
        return origin.credential(link) ?: throw IOException("Invalid pair record.")
    }

    fun save(
        origin: DirectOrigin,
        link: String,
    ): String {
        val token = requireNotNull(origin.credential(link)) { "Invalid pairing code." }
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, existingKey() ?: createKey())
        val nonce = cipher.iv
        check(nonce.size == NONCE_BYTES)
        val ciphertext = cipher.doFinal(link.encodeToByteArray())
        try {
            Files.write(pending, nonce + ciphertext)
            Files.move(pending, record, ATOMIC_MOVE, REPLACE_EXISTING)
        } finally {
            Files.deleteIfExists(pending)
        }
        return token
    }

    fun forget() {
        Files.deleteIfExists(pending)
        Files.deleteIfExists(record)
        keyStore().deleteEntry(ALIAS)
    }

    private fun keyStore(): KeyStore = KeyStore.getInstance(KEYSTORE).apply { load(null) }

    private fun existingKey(): SecretKey? = keyStore().getKey(ALIAS, null) as SecretKey?

    private fun createKey(): SecretKey =
        KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE).run {
            init(
                KeyGenParameterSpec
                    .Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                    .setKeySize(256)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .build(),
            )
            generateKey()
        }

    private companion object {
        const val KEYSTORE = "AndroidKeyStore"
        const val ALIAS = "dogsled-device-pair"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val NONCE_BYTES = 12
        const val TAG_BITS = 128
    }
}
