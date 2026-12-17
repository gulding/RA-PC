package com.rapc.app.remote

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.net.ConnectivityManager
import android.view.Surface
import com.rapc.app.crypto.RapcCrypto
import com.rapc.app.model.DisplayInfo
import com.rapc.app.model.InputMode
import com.rapc.app.model.PcProfile
import com.rapc.app.model.QualityPreset
import com.rapc.app.model.RemoteSessionUiState
import com.rapc.app.nativecore.RapcNativeClient
import com.rapc.app.nativecore.RapcSessionCallback
import com.rapc.app.network.NetworkQualityMonitor
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.serialization.json.Json

class RemoteSessionManager(
    private val appContext: Context,
    private val onClipboardReceived: (String) -> Unit
) {
    private val json = Json { ignoreUnknownKeys = true }
    private val networkMonitor = NetworkQualityMonitor(appContext)
    private var networkCallback: ConnectivityManager.NetworkCallback? = null
    private var lastAppliedWifiState: Boolean? = null

    private val _state = MutableStateFlow(RemoteSessionUiState())
    val state: StateFlow<RemoteSessionUiState> = _state.asStateFlow()

    @Volatile
    private var nativeHandle: Long = 0L

    private val decoder = H264SurfaceDecoder(
        onNeedKeyframe = {
            val h = nativeHandle
            if (h != 0L) RapcNativeClient.nativeRequestKeyframe(h)
        }
    )

    fun attachSurface(surface: Surface?) {
        decoder.attachSurface(surface)
    }

    fun connect(profile: PcProfile, preset: QualityPreset = QualityPreset.SMART_AUTO) {
        disconnect()
        if (!RapcNativeClient.isLoaded) {
            _state.value = RemoteSessionUiState(
                disconnectReason = "Native Rust QUIC library (librapc_client_core.so) not loaded"
            )
            return
        }

        val resolved = networkMonitor.resolve(preset)
        lastAppliedWifiState = resolved.isWifi

        _state.value = RemoteSessionUiState(
            connecting = true,
            connected = false,
            viewOnly = profile.defaultViewOnly,
            qualityPreset = preset,
            qualitySummary = resolved.summary
        )

        // Live Wi-Fi <-> 4G/5G switching when Smart Auto is active
        networkCallback = networkMonitor.registerChangeListener { isWifiNow ->
            if (_state.value.qualityPreset == QualityPreset.SMART_AUTO && lastAppliedWifiState != isWifiNow) {
                lastAppliedWifiState = isWifiNow
                val next = networkMonitor.resolve(QualityPreset.SMART_AUTO)
                _state.update { it.copy(qualitySummary = next.summary) }
                val h = nativeHandle
                if (h != 0L) {
                    RapcNativeClient.nativeSetQuality(h, next.width, next.height, next.fps, next.bitrateKbps)
                }
            }
        }

        val callback = object : RapcSessionCallback {
            override fun signChallenge(canonicalPayload: ByteArray): String? {
                return runCatching {
                    RapcCrypto.signBytesBase64(profile.id, canonicalPayload)
                }.getOrNull()
            }

            override fun onConnected(
                route: String,
                sessionId: String,
                width: Int,
                height: Int,
                fps: Int,
                bitrateKbps: Int,
                encoderName: String,
                displaysJson: String,
                activeDisplay: Int
            ) {
                val displays = runCatching {
                    json.decodeFromString<List<DisplayInfo>>(displaysJson)
                }.getOrDefault(emptyList())
                _state.update {
                    it.copy(
                        connecting = false,
                        connected = true,
                        route = route,
                        sessionId = sessionId,
                        width = width,
                        height = height,
                        fps = fps,
                        kbps = bitrateKbps,
                        encoderName = encoderName,
                        displays = displays,
                        activeDisplay = activeDisplay,
                        disconnectReason = null
                    )
                }
            }

            override fun onVideoFrame(
                frameId: Long,
                ptsUs: Long,
                width: Int,
                height: Int,
                isKeyframe: Boolean,
                nalBytes: ByteArray
            ) {
                decoder.submitFrame(ptsUs, width, height, isKeyframe, nalBytes)
            }

            override fun onStreamConfig(
                width: Int,
                height: Int,
                fps: Int,
                bitrateKbps: Int,
                activeDisplay: Int,
                encoderName: String
            ) {
                _state.update {
                    it.copy(
                        width = width,
                        height = height,
                        fps = fps,
                        kbps = bitrateKbps,
                        activeDisplay = activeDisplay,
                        encoderName = encoderName
                    )
                }
            }

            override fun onClipboard(text: String) {
                runCatching {
                    val cm = appContext.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                    cm.setPrimaryClip(ClipData.newPlainText("RA-PC Clipboard", text))
                }
                onClipboardReceived(text)
            }

            override fun onStats(route: String, rttMs: Int, fps: Int, kbps: Int) {
                _state.update {
                    it.copy(route = route, rttMs = rttMs, fps = fps, kbps = kbps)
                }
            }

            override fun onDisconnected(reason: String) {
                nativeHandle = 0L
                _state.update {
                    it.copy(
                        connecting = false,
                        connected = false,
                        disconnectReason = reason
                    )
                }
            }
        }

        nativeHandle = RapcNativeClient.nativeConnect(
            lanHost = profile.lanHost.ifBlank { null },
            wanHost = profile.wanHost.ifBlank { null },
            irohId = profile.irohId.ifBlank { null },
            quicPort = profile.quicPort,
            certFpHex = profile.certFingerprintSha256,
            deviceId = profile.deviceId,
            maxWidth = resolved.width,
            maxHeight = resolved.height,
            targetFps = resolved.fps,
            bitrateKbps = resolved.bitrateKbps,
            viewOnly = profile.defaultViewOnly,
            callback = callback
        )
    }

    fun sendMouseMoveRel(dx: Float, dy: Float) {
        val h = nativeHandle
        if (h != 0L && !_state.value.viewOnly) {
            RapcNativeClient.nativeSendMouseMove(h, true, dx, dy)
        }
    }

    fun sendMouseMoveAbs(nx: Float, ny: Float) {
        val h = nativeHandle
        if (h != 0L && !_state.value.viewOnly) {
            RapcNativeClient.nativeSendMouseMove(h, false, nx.coerceIn(0f, 1f), ny.coerceIn(0f, 1f))
        }
    }

    fun sendMouseButton(buttonCode: Int, down: Boolean) {
        val h = nativeHandle
        if (h != 0L && !_state.value.viewOnly) {
            RapcNativeClient.nativeSendMouseButton(h, buttonCode, down)
        }
    }

    fun sendClick(buttonCode: Int) {
        sendMouseButton(buttonCode, true)
        sendMouseButton(buttonCode, false)
    }

    fun sendScroll(dx: Int, dy: Int) {
        val h = nativeHandle
        if (h != 0L && !_state.value.viewOnly) {
            RapcNativeClient.nativeSendMouseWheel(h, dx, dy)
        }
    }

    fun sendKey(vk: Int, down: Boolean) {
        val h = nativeHandle
        if (h != 0L && !_state.value.viewOnly) {
            RapcNativeClient.nativeSendKey(h, vk, down)
        }
    }

    fun tapKey(vk: Int) {
        sendKey(vk, true)
        sendKey(vk, false)
    }

    fun sendUnicode(text: String) {
        val h = nativeHandle
        if (h != 0L && text.isNotEmpty() && !_state.value.viewOnly) {
            RapcNativeClient.nativeSendUnicode(h, text)
        }
    }

    fun sendCtrlAltDel() {
        val h = nativeHandle
        if (h != 0L && !_state.value.viewOnly) {
            RapcNativeClient.nativeSendSas(h)
        }
    }

    fun setViewOnly(viewOnly: Boolean) {
        _state.update { it.copy(viewOnly = viewOnly) }
        val h = nativeHandle
        if (h != 0L) RapcNativeClient.nativeSetViewOnly(h, viewOnly)
    }

    fun setInputMode(mode: InputMode) {
        _state.update { it.copy(inputMode = mode) }
    }

    fun setQualityPreset(preset: QualityPreset) {
        val resolved = networkMonitor.resolve(preset)
        lastAppliedWifiState = resolved.isWifi
        _state.update { it.copy(qualityPreset = preset, qualitySummary = resolved.summary) }
        val h = nativeHandle
        if (h != 0L) {
            RapcNativeClient.nativeSetQuality(
                h,
                resolved.width,
                resolved.height,
                resolved.fps,
                resolved.bitrateKbps
            )
        }
    }

    fun selectDisplay(index: Int) {
        val h = nativeHandle
        if (h != 0L) RapcNativeClient.nativeSelectDisplay(h, index)
    }

    fun pushLocalClipboardToPc(): Boolean {
        val h = nativeHandle
        if (h == 0L || _state.value.viewOnly) return false
        val cm = appContext.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val text = cm.primaryClip?.getItemAt(0)?.coerceToText(appContext)?.toString() ?: return false
        if (text.isEmpty()) return false
        RapcNativeClient.nativeSendClipboard(h, text)
        return true
    }

    fun pullClipboardFromPc() {
        val h = nativeHandle
        if (h != 0L) RapcNativeClient.nativePullClipboard(h)
    }

    fun disconnect() {
        networkMonitor.unregisterChangeListener(networkCallback)
        networkCallback = null
        lastAppliedWifiState = null
        val h = nativeHandle
        nativeHandle = 0L
        if (h != 0L) {
            RapcNativeClient.nativeDisconnect(h)
        }
        decoder.release()
        _state.value = RemoteSessionUiState()
    }
}
