package dev.oxideck.app.link

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.math.BigInteger
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.PrivateKey
import java.security.Signature
import java.security.interfaces.ECPublicKey
import java.security.spec.ECGenParameterSpec
import java.util.Base64

/** This device's own key. It is made inside Android's key storage and can't be copied out. */
object DeviceKey {
    private const val ALIAS = "oxideck-device"
    private val store: KeyStore by lazy { KeyStore.getInstance("AndroidKeyStore").apply { load(null) } }

    /** Uncompressed P-256 point, base64. */
    fun publicKey(): String {
        ensureExists()
        val point = (store.getCertificate(ALIAS).publicKey as ECPublicKey).w
        val bytes = byteArrayOf(4) + point.affineX.to32Bytes() + point.affineY.to32Bytes()
        return Base64.getEncoder().encodeToString(bytes)
    }

    fun sign(text: String): String {
        ensureExists()
        val signature = Signature.getInstance("SHA256withECDSA").run {
            initSign(store.getKey(ALIAS, null) as PrivateKey)
            update(text.toByteArray())
            sign()
        }
        return Base64.getEncoder().encodeToString(signature)
    }

    @Synchronized
    private fun ensureExists() {
        if (store.containsAlias(ALIAS)) return
        val spec = KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_SIGN)
            .setAlgorithmParameterSpec(ECGenParameterSpec("secp256r1"))
            .setDigests(KeyProperties.DIGEST_SHA256)
            .build()
        KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_EC, "AndroidKeyStore")
            .apply { initialize(spec) }
            .generateKeyPair()
    }
}

/** Without the extra sign byte, and padded with zeros. */
internal fun BigInteger.to32Bytes(): ByteArray {
    val bytes = toByteArray().dropWhile { it == 0.toByte() }.toByteArray()
    return ByteArray(32 - bytes.size) + bytes
}
