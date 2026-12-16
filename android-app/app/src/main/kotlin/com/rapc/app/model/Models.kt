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
    val maxWidth: Int,
    val maxHeight: Int,
    val fps: Int,
    val bitrateKbps: Int
) {
    AUTO("Auto (Adaptive)", 1280, 720, 45, 4500),
    CRISP_LAN("Crisp (LAN 1080p)", 1920, 1080, 60, 10000),
    DATA_SAVER("Data Saver (4G/5G)", 960, 540, 30, 1500)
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
    val width: Int = 1280,
    val height: Int = 720,
    val fps: Int = 0,
    val rttMs: Int = 0,
    val kbps: Int = 0,
    val encoderName: String = "",
    val displays: List<DisplayInfo> = emptyList(),
    val activeDisplay: Int = 0,
    val viewOnly: Boolean = false,
    val inputMode: InputMode = InputMode.TRACKPAD,
    val qualityPreset: QualityPreset = QualityPreset.AUTO,
    val disconnectReason: String? = null
)
