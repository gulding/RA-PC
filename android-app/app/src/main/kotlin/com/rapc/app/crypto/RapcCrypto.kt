package com.rapc.app.crypto

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.MessageDigest
import java.security.PrivateKey
import java.security.Signature
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.security.spec.ECGenParameterSpec
import javax.net.ssl.HostnameVerifier
import javax.net.ssl.SSLContext
import javax.net.ssl.TrustManager
import javax.net.ssl.X509TrustManager

/**
 * Hardware-backed Android Keystore ECDSA P-256 identity & certificate-pinned TLS 1.3 verifier.
 * The private key is generated inside TEE / StrongBox and never leaves the secure chip.
 */
object RapcCrypto {
    private const val ANDROID_KEYSTORE = "AndroidKeyStore"
    private const val KEY_ALIAS_PREFIX = "rapc_p256_"

    fun keyAliasFor(profileId: String): String = "$KEY_ALIAS_PREFIX$profileId"

    fun ensureHardwareKeypair(profileId: String): String {
        val alias = keyAliasFor(profileId)
        val ks = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        if (!ks.containsAlias(alias)) {
            val kpg = KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_EC, ANDROID_KEYSTORE)
            val spec = KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_SIGN)
                .setAlgorithmParameterSpec(ECGenParameterSpec("secp256r1"))
                .setDigests(KeyProperties.DIGEST_SHA256)
                .build()
            kpg.initialize(spec)
            kpg.generateKeyPair()
        }
        val pubBytes = ks.getCertificate(alias).publicKey.encoded
        return Base64.encodeToString(pubBytes, Base64.NO_WRAP)
    }

    fun deleteKeypair(profileId: String) {
        runCatching {
            val ks = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
            val alias = keyAliasFor(profileId)
            if (ks.containsAlias(alias)) {
                ks.deleteEntry(alias)
            }
        }
    }

    /**
     * Signs raw payload bytes using hardware-backed Android Keystore ECDSA P-256 (SHA256withECDSA).
     * Returns Base64 ASN.1 DER signature matching rapc-protocol verification.
     */
    fun signBytesBase64(profileId: String, payload: ByteArray): String {
        val ks = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        val privateKey = ks.getKey(keyAliasFor(profileId), null) as PrivateKey
        val sig = Signature.getInstance("SHA256withECDSA")
        sig.initSign(privateKey)
        sig.update(payload)
        return Base64.encodeToString(sig.sign(), Base64.NO_WRAP)
    }

    fun sha256Hex(bytes: ByteArray): String {
        val digest = MessageDigest.getInstance("SHA-256").digest(bytes)
        return digest.joinToString("") { "%02x".format(it) }
    }

    fun buildHttpCanonicalPayload(
        method: String,
        pathAndQuery: String,
        timestamp: Long,
        nonce: String,
        body: ByteArray
    ): ByteArray {
        val bodyHash = sha256Hex(body)
        return "${method.uppercase()}\n$pathAndQuery\n$timestamp\n$nonce\n$bodyHash"
            .toByteArray(Charsets.UTF_8)
    }

    fun constantTimeEquals(a: ByteArray, b: ByteArray): Boolean {
        if (a.size != b.size) return false
        var diff = 0
        for (i in a.indices) {
            diff = diff or (a[i].toInt() xor b[i].toInt())
        }
        return diff == 0
    }

    /**
     * Creates a pinned TLS 1.3 SSLContext + TrustManager + HostnameVerifier that strictly checks
     * the exact SHA-256 DER fingerprint of the server's leaf certificate in constant time.
     */
    fun buildPinnedTls(expectedFpHex: String): Triple<SSLContext, X509TrustManager, HostnameVerifier> {
        val expectedLower = expectedFpHex.trim().lowercase().toByteArray(Charsets.US_ASCII)

        val trustManager = object : X509TrustManager {
            override fun checkClientTrusted(chain: Array<X509Certificate>, authType: String) {
                throw CertificateException("Client certs not used")
            }

            override fun checkServerTrusted(chain: Array<X509Certificate>, authType: String) {
                if (chain.isEmpty()) throw CertificateException("Empty server cert chain")
                val actualHex = sha256Hex(chain[0].encoded).toByteArray(Charsets.US_ASCII)
                if (!constantTimeEquals(actualHex, expectedLower)) {
                    throw CertificateException("Pinned TLS certificate SHA-256 mismatch!")
                }
            }

            override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
        }

        val sslContext = SSLContext.getInstance("TLSv1.3").apply {
            init(null, arrayOf<TrustManager>(trustManager), null)
        }

        // Explicitly re-verify leaf cert SHA-256 inside HostnameVerifier so LAN/mDNS/Tailscale IPs work safely
        val hostnameVerifier = HostnameVerifier { _, session ->
            runCatching {
                val certs = session.peerCertificates
                if (certs.isEmpty()) return@runCatching false
                val leaf = certs[0] as? X509Certificate ?: return@runCatching false
                val actualHex = sha256Hex(leaf.encoded).toByteArray(Charsets.US_ASCII)
                constantTimeEquals(actualHex, expectedLower)
            }.getOrDefault(false)
        }

        return Triple(sslContext, trustManager, hostnameVerifier)
    }
}
