package com.rapc.app.network

import android.os.Build
import com.rapc.app.crypto.RapcCrypto
import com.rapc.app.model.IrohPairEnvelope
import com.rapc.app.model.IrohRpcEnvelope
import com.rapc.app.model.PairRequest
import com.rapc.app.model.PairResponse
import com.rapc.app.model.PairingQrPayload
import com.rapc.app.model.PcProfile
import com.rapc.app.model.PowerRequest
import com.rapc.app.model.PowerResponse
import com.rapc.app.model.StatusResponse
import com.rapc.app.nativecore.RapcNativeClient
import com.rapc.app.nativecore.RapcRpcSigner
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import java.util.UUID
import java.util.concurrent.TimeUnit

class RapcApiClient {
    private val json = Json { ignoreUnknownKeys = true; encodeDefaults = true }
    private val jsonMedia = "application/json; charset=utf-8".toMediaType()

    private fun pinnedClient(certFpHex: String, timeoutMs: Long): OkHttpClient {
        val (sslCtx, tm, verifier) = RapcCrypto.buildPinnedTls(certFpHex)
        return OkHttpClient.Builder()
            .sslSocketFactory(sslCtx.socketFactory, tm)
            .hostnameVerifier(verifier)
            .connectTimeout(timeoutMs, TimeUnit.MILLISECONDS)
            .readTimeout(timeoutMs, TimeUnit.MILLISECONDS)
            .writeTimeout(timeoutMs, TimeUnit.MILLISECONDS)
            .build()
    }

    suspend fun pairFromQr(qr: PairingQrPayload): Result<PcProfile> = withContext(Dispatchers.IO) {
        runCatching {
            val profileId = UUID.randomUUID().toString()
            val pubSpkiB64 = RapcCrypto.ensureHardwareKeypair(profileId)
            val deviceName = "${Build.MANUFACTURER} ${Build.MODEL}".trim()
            val reqObj = PairRequest(
                pairingToken = qr.tok,
                deviceName = deviceName,
                publicKeySpkiB64 = pubSpkiB64
            )
            val bodyBytes = json.encodeToString(reqObj).toByteArray(Charsets.UTF_8)

            val hosts = buildList {
                if (qr.host.isNotBlank()) add(qr.host)
                if (!qr.wan.isNullOrBlank()) add(qr.wan)
            }
            var lastErr: Throwable? = null
            var pairResp: PairResponse? = null

            for (host in hosts) {
                runCatching {
                    val timeout = if (!qr.iroh.isNullOrBlank()) 2200L else 4000L
                    val client = pinnedClient(qr.fp, timeout)
                    val req = Request.Builder()
                        .url("https://$host:${qr.port}/api/v1/pair")
                        .post(bodyBytes.toRequestBody(jsonMedia))
                        .build()
                    client.newCall(req).execute().use { resp ->
                        val text = resp.body?.string().orEmpty()
                        if (!resp.isSuccessful) {
                            error("HTTP ${resp.code}: $text")
                        }
                        pairResp = json.decodeFromString<PairResponse>(text)
                    }
                }.onFailure { lastErr = it }
                if (pairResp != null) break
            }

            // Automatic fallback: Pair directly over Built-In Iroh P2P (works even on 4G/5G!)
            if (pairResp == null && !qr.iroh.isNullOrBlank() && RapcNativeClient.isLoaded) {
                runCatching {
                    val raw = RapcNativeClient.nativeIrohPair(
                        irohId = qr.iroh,
                        pairingToken = qr.tok,
                        deviceName = deviceName,
                        publicKeySpkiB64 = pubSpkiB64
                    )
                    val env = json.decodeFromString<IrohPairEnvelope>(raw)
                    if (!env.ok) error(env.error ?: "Iroh P2P pairing failed")
                    pairResp = env.pair ?: error("Empty P2P pair response")
                }.onFailure { lastErr = it }
            }

            val resp = pairResp ?: run {
                RapcCrypto.deleteKeypair(profileId)
                throw (lastErr ?: IllegalStateException("Pairing failed"))
            }

            PcProfile(
                id = profileId,
                name = resp.pcName.ifBlank { qr.name },
                lanHost = qr.host,
                wanHost = resp.wanHost ?: qr.wan.orEmpty(),
                irohId = resp.irohId ?: qr.iroh.orEmpty(),
                httpsPort = qr.port,
                quicPort = resp.quicPort,
                macAddress = resp.mac.ifBlank { qr.mac },
                broadcastIp = resp.broadcast.ifBlank { qr.bcast },
                certFingerprintSha256 = qr.fp.lowercase(),
                deviceId = resp.deviceId
            )
        }
    }

    private fun buildSignedRequest(
        profile: PcProfile,
        host: String,
        method: String,
        path: String,
        bodyBytes: ByteArray? = null
    ): Request {
        val rawBody = bodyBytes ?: ByteArray(0)
        val ts = System.currentTimeMillis() / 1000L
        val nonce = UUID.randomUUID().toString()
        val canonical = RapcCrypto.buildHttpCanonicalPayload(method, path, ts, nonce, rawBody)
        val sigB64 = RapcCrypto.signBytesBase64(profile.id, canonical)

        val builder = Request.Builder()
            .url("https://$host:${profile.httpsPort}$path")
            .header("X-Rapc-Device-Id", profile.deviceId)
            .header("X-Rapc-Timestamp", ts.toString())
            .header("X-Rapc-Nonce", nonce)
            .header("X-Rapc-Signature", sigB64)

        return when (method.uppercase()) {
            "POST" -> builder.post(rawBody.toRequestBody(jsonMedia)).build()
            "DELETE" -> builder.delete().build()
            else -> builder.get().build()
        }
    }

    private suspend fun <T> executeWithFailover(
        profile: PcProfile,
        block: (host: String, routeLabel: String, timeoutMs: Long) -> T
    ): Result<Pair<String, T>> = withContext(Dispatchers.IO) {
        val routes = buildList {
            if (profile.lanHost.isNotBlank()) {
                val lanTimeout = if (profile.wanHost.isNotBlank()) 1200L else 3500L
                add(Triple(profile.lanHost, "LAN", lanTimeout))
            }
            if (profile.wanHost.isNotBlank()) {
                add(Triple(profile.wanHost, "WAN (Tailscale)", 4500L))
            }
        }
        var lastError: Throwable? = null
        for ((host, label, timeoutMs) in routes) {
            val res = runCatching { block(host, label, timeoutMs) }
            if (res.isSuccess) {
                return@withContext Result.success(label to res.getOrThrow())
            }
            lastError = res.exceptionOrNull()
        }
        Result.failure(lastError ?: IllegalStateException("No LAN or WAN host configured"))
    }

    private fun callIrohRpc(profile: PcProfile, rpcJson: String): IrohRpcEnvelope {
        check(profile.irohId.isNotBlank()) { "No built-in P2P ID configured" }
        check(RapcNativeClient.isLoaded) { "Rust native library not loaded" }
        val signer = object : RapcRpcSigner {
            override fun signChallenge(canonicalPayload: ByteArray): String? =
                runCatching { RapcCrypto.signBytesBase64(profile.id, canonicalPayload) }.getOrNull()
        }
        val raw = RapcNativeClient.nativeIrohRpc(
            irohId = profile.irohId,
            certFpHex = profile.certFingerprintSha256,
            deviceId = profile.deviceId,
            rpcJson = rpcJson,
            signer = signer
        )
        val env = json.decodeFromString<IrohRpcEnvelope>(raw)
        if (!env.ok) error(env.error ?: "Iroh P2P RPC failed")
        return env
    }

    suspend fun fetchStatus(profile: PcProfile): Result<Pair<String, StatusResponse>> {
        val direct = executeWithFailover(profile) { host, _, timeoutMs ->
            val client = pinnedClient(profile.certFingerprintSha256, timeoutMs)
            val req = buildSignedRequest(profile, host, "GET", "/api/v1/status")
            client.newCall(req).execute().use { resp ->
                val text = resp.body?.string().orEmpty()
                if (!resp.isSuccessful) error("HTTP ${resp.code}: $text")
                json.decodeFromString<StatusResponse>(text)
            }
        }
        if (direct.isSuccess || profile.irohId.isBlank()) return direct
        return withContext(Dispatchers.IO) {
            runCatching {
                val env = callIrohRpc(profile, """{"rpc":"status"}""")
                val st = env.status ?: error("Empty P2P status payload")
                env.route to st
            }
        }
    }

    suspend fun sendPowerAction(
        profile: PcProfile,
        action: String,
        delaySeconds: Long = 0
    ): Result<Pair<String, PowerResponse>> {
        val powerReq = PowerRequest(action = action, delaySeconds = delaySeconds, message = "Triggered by RA-PC")
        val direct = executeWithFailover(profile) { host, _, timeoutMs ->
            val client = pinnedClient(profile.certFingerprintSha256, timeoutMs)
            val payload = json.encodeToString(powerReq).toByteArray(Charsets.UTF_8)
            val req = buildSignedRequest(profile, host, "POST", "/api/v1/power", payload)
            client.newCall(req).execute().use { resp ->
                val text = resp.body?.string().orEmpty()
                if (!resp.isSuccessful) error("HTTP ${resp.code}: $text")
                json.decodeFromString<PowerResponse>(text)
            }
        }
        if (direct.isSuccess || profile.irohId.isBlank()) return direct
        return withContext(Dispatchers.IO) {
            runCatching {
                val rpcJson = """{"rpc":"power","action":"$action","delay_seconds":$delaySeconds,"message":"Triggered by RA-PC"}"""
                val env = callIrohRpc(profile, rpcJson)
                val pr = env.power ?: error("Empty P2P power response")
                env.route to pr
            }
        }
    }

    suspend fun kickActiveSession(profile: PcProfile): Result<Pair<String, Unit>> {
        val direct = executeWithFailover(profile) { host, _, timeoutMs ->
            val client = pinnedClient(profile.certFingerprintSha256, timeoutMs)
            val req = buildSignedRequest(profile, host, "POST", "/api/v1/session/kick", ByteArray(0))
            client.newCall(req).execute().use { resp ->
                if (!resp.isSuccessful) error("HTTP ${resp.code}")
            }
        }
        if (direct.isSuccess || profile.irohId.isBlank()) return direct
        return withContext(Dispatchers.IO) {
            runCatching {
                val env = callIrohRpc(profile, """{"rpc":"kick"}""")
                env.route to Unit
            }
        }
    }
}
