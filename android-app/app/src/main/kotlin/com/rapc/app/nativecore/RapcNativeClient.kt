package com.rapc.app.nativecore

/**
 * Callback interface invoked directly from the shared Rust QUIC client core (`librapc_client_core.so`).
 * Note: methods are called on Rust Tokio background threads; UI updates must dispatch to Main.
 */
interface RapcSessionCallback {
    fun signChallenge(canonicalPayload: ByteArray): String?
    fun onConnected(
        route: String,
        sessionId: String,
        width: Int,
        height: Int,
        fps: Int,
        bitrateKbps: Int,
        encoderName: String,
        displaysJson: String,
        activeDisplay: Int
    )
    fun onVideoFrame(
        frameId: Long,
        ptsUs: Long,
        width: Int,
        height: Int,
        isKeyframe: Boolean,
        nalBytes: ByteArray
    )
    fun onStreamConfig(
        width: Int,
        height: Int,
        fps: Int,
        bitrateKbps: Int,
        activeDisplay: Int,
        encoderName: String
    )
    fun onClipboard(text: String)
    fun onStats(route: String, rttMs: Int, fps: Int, kbps: Int)
    fun onDisconnected(reason: String)
}

interface RapcRpcSigner {
    fun signChallenge(canonicalPayload: ByteArray): String?
}

/**
 * JNI bridge into the compiled Rust QUIC + Built-In Iroh P2P client library (`librapc_client_core.so`).
 */
object RapcNativeClient {
    @Volatile
    var isLoaded: Boolean = false
        private set

    init {
        runCatching {
            System.loadLibrary("rapc_client_core")
            nativeInitLogging()
            isLoaded = true
        }
    }

    @JvmStatic
    external fun nativeInitLogging()

    @JvmStatic
    external fun nativeConnect(
        lanHost: String?,
        wanHost: String?,
        irohId: String?,
        quicPort: Int,
        certFpHex: String,
        deviceId: String,
        maxWidth: Int,
        maxHeight: Int,
        targetFps: Int,
        bitrateKbps: Int,
        viewOnly: Boolean,
        callback: RapcSessionCallback
    ): Long

    @JvmStatic
    external fun nativeIrohRpc(
        irohId: String,
        certFpHex: String,
        deviceId: String,
        rpcJson: String,
        signer: RapcRpcSigner
    ): String

    @JvmStatic
    external fun nativeIrohPair(
        irohId: String,
        pairingToken: String,
        deviceName: String,
        publicKeySpkiB64: String
    ): String

    @JvmStatic
    external fun nativeSendMouseMove(handle: Long, relative: Boolean, x: Float, y: Float)

    @JvmStatic
    external fun nativeSendMouseButton(handle: Long, buttonCode: Int, down: Boolean)

    @JvmStatic
    external fun nativeSendMouseWheel(handle: Long, dx: Int, dy: Int)

    @JvmStatic
    external fun nativeSendKey(handle: Long, vk: Int, down: Boolean)

    @JvmStatic
    external fun nativeSendUnicode(handle: Long, text: String)

    @JvmStatic
    external fun nativeSendSas(handle: Long)

    @JvmStatic
    external fun nativeRequestKeyframe(handle: Long)

    @JvmStatic
    external fun nativeSetQuality(
        handle: Long,
        maxWidth: Int,
        maxHeight: Int,
        targetFps: Int,
        bitrateKbps: Int
    )

    @JvmStatic
    external fun nativeSelectDisplay(handle: Long, displayIndex: Int)

    @JvmStatic
    external fun nativeSetViewOnly(handle: Long, viewOnly: Boolean)

    @JvmStatic
    external fun nativeSendClipboard(handle: Long, text: String)

    @JvmStatic
    external fun nativePullClipboard(handle: Long)

    @JvmStatic
    external fun nativeDisconnect(handle: Long)
}
