package com.rapc.app.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

@Serializable
data class PairingQrPayload(
    val v: Int = 1,
    val app: String = "rapc",
    val name: String,
    val host: String,
    val wan: String? = null,
    val iroh: String? = null,
    val port: Int = 51830,
    val qport: Int = 51832,
    val mac: String = "",
    val bcast: String = "255.255.255.255",
    val fp: String,
    val tok: String
)

@Serializable
data class PcProfile(
    val id: String,
    val name: String,
    val lanHost: String,
    val wanHost: String = "",
    val irohId: String = "",
    val httpsPort: Int = 51830,
    val quicPort: Int = 51832,
    val macAddress: String = "",
    val broadcastIp: String = "255.255.255.255",
    val certFingerprintSha256: String,
    val deviceId: String,
    val requireBiometricForRemote: Boolean = true,
    val requireBiometricForPower: Boolean = true,
    val defaultViewOnly: Boolean = false
)

@Serializable
data class PairRequest(
    @SerialName("pairing_token") val pairingToken: String,
    @SerialName("device_name") val deviceName: String,
    @SerialName("public_key_spki_b64") val publicKeySpkiB64: String
)

@Serializable
data class PowerCapabilities(
    val sleep: Boolean = true,
    val hibernate: Boolean = true,
    @SerialName("uefi_restart") val uefiRestart: Boolean = true,
    @SerialName("remote_desktop") val remoteDesktop: Boolean = true,
    @SerialName("dry_run") val dryRun: Boolean = false
)

@Serializable
data class PairResponse(
    @SerialName("device_id") val deviceId: String,
    @SerialName("pc_name") val pcName: String,
    val mac: String = "",
    val broadcast: String = "255.255.255.255",
    @SerialName("wan_host") val wanHost: String? = null,
    @SerialName("iroh_id") val irohId: String? = null,
    @SerialName("quic_port") val quicPort: Int = 51832,
    val capabilities: PowerCapabilities = PowerCapabilities()
)

@Serializable
data class IrohRpcEnvelope(
    val ok: Boolean = false,
    val route: String = "P2P Anywhere",
    val error: String? = null,
    val status: StatusResponse? = null,
    val power: PowerResponse? = null,
    val kicked: Boolean? = null
)

@Serializable
data class IrohPairEnvelope(
    val ok: Boolean = false,
    val route: String = "P2P Anywhere",
    val error: String? = null,
    val pair: PairResponse? = null
)

enum class RotationPolicy(val label: String, val shortLabel: String) {
    AUTO("Auto (Full Sensor)", "Auto"),
    LANDSCAPE("Lock Landscape", "Land"),
    PORTRAIT("Lock Portrait", "Port");

    fun next(): RotationPolicy = when (this) {
        AUTO -> LANDSCAPE
        LANDSCAPE -> PORTRAIT
        PORTRAIT -> AUTO
    }
}

@Serializable
data class AppUiPrefs(
    val daisyTheme: String = "night",
    val rotationPolicyName: String = "AUTO",
    val defaultInputModeName: String = "TRACKPAD",
    val defaultQualityPresetName: String = "SMART_AUTO"
) {
    val rotationPolicy: RotationPolicy
        get() = RotationPolicy.entries.find { it.name == rotationPolicyName } ?: RotationPolicy.AUTO

    val defaultInputMode: InputMode
        get() = InputMode.entries.find { it.name == defaultInputModeName } ?: InputMode.TRACKPAD

    val defaultQualityPreset: QualityPreset
        get() = QualityPreset.entries.find { it.name == defaultQualityPresetName } ?: QualityPreset.SMART_AUTO
}

@Serializable
data class PendingActionInfo(
    val action: String,
    @SerialName("execute_at_unix") val executeAtUnix: Long,
    @SerialName("remaining_seconds") val remainingSeconds: Long
)

@Serializable
data class ActiveSessionInfo(
    @SerialName("session_id") val sessionId: String,
    @SerialName("device_id") val deviceId: String,
    @SerialName("device_name") val deviceName: String,
    @SerialName("peer_addr") val peerAddr: String,
    @SerialName("started_at_unix") val startedAtUnix: Long,
    @SerialName("view_only") val viewOnly: Boolean
)

@Serializable
data class StatusResponse(
    @SerialName("pc_name") val pcName: String,
    @SerialName("uptime_seconds") val uptimeSeconds: Long,
    val version: String,
    @SerialName("quic_port") val quicPort: Int = 51832,
    @SerialName("dry_run") val dryRun: Boolean = false,
    val capabilities: PowerCapabilities = PowerCapabilities(),
    @SerialName("pending_action") val pendingAction: PendingActionInfo? = null,
    @SerialName("active_session") val activeSession: ActiveSessionInfo? = null
)

@Serializable
data class PowerRequest(
    val action: String,
    @SerialName("delay_seconds") val delaySeconds: Long = 0,
    val message: String? = null
)

@Serializable
data class PowerResponse(
    val ok: Boolean,
    val action: String,
    val message: String,
    @SerialName("execute_at_unix") val executeAtUnix: Long? = null
)

@Serializable
data class DisplayInfo(
    val index: Int = 0,
    val name: String = "Primary",
    val width: Int = 1920,
    val height: Int = 1080,
    val left: Int = 0,
    val top: Int = 0,
    val primary: Boolean = true
)

enum class QualityPreset(
    val label: String,
    val shortLabel: String,
    val maxWidth: Int,
    val maxHeight: Int,
    val fps: Int,
    val bitrateKbps: Int
) {
    SMART_AUTO("Smart Auto (Wi-Fi Best / 4G-5G Adaptive)", "Smart", 1920, 1080, 90, 18000),
    ULTRA_120("Ultra 1080p 120fps (Wi-Fi 6)", "120fps", 1920, 1080, 120, 25000),
    BEST_WIFI("Best 1080p 90fps", "90fps", 1920, 1080, 90, 18000),
    ADAPTIVE_MOBILE("Adaptive 720p 60fps", "Adapt", 1280, 720, 60, 4500),
    DATA_SAVER("Data Saver 540p 30fps", "Saver", 960, 540, 30, 1500)
}

enum class InputMode(val label: String) {
    TRACKPAD("Trackpad"),
    DIRECT_TOUCH("Touch")
}

data class PcLiveStatus(
    val online: Boolean = false,
    val route: String = "Offline",
    val status: StatusResponse? = null,
    val lastError: String? = null
)

data class RemoteSessionUiState(
    val connecting: Boolean = false,
    val connected: Boolean = false,
    val route: String = "",
    val sessionId: String = "",
    val width: Int = 1920,
    val height: Int = 1080,
    val fps: Int = 0,
    val rttMs: Int = 0,
    val kbps: Int = 0,
    val encoderName: String = "",
    val displays: List<DisplayInfo> = emptyList(),
    val activeDisplay: Int = 0,
    val viewOnly: Boolean = false,
    val inputMode: InputMode = InputMode.TRACKPAD,
    val qualityPreset: QualityPreset = QualityPreset.SMART_AUTO,
    val qualitySummary: String = "",
    val disconnectReason: String? = null
)
