package com.rapc.app.ui

import android.app.Application
import androidx.fragment.app.FragmentActivity
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.rapc.app.crypto.BiometricHelper
import com.rapc.app.crypto.RapcCrypto
import com.rapc.app.data.PcRepository
import com.rapc.app.model.PairingQrPayload
import com.rapc.app.model.PcLiveStatus
import com.rapc.app.model.PcProfile
import com.rapc.app.model.QualityPreset
import com.rapc.app.model.RemoteSessionUiState
import com.rapc.app.network.RapcApiClient
import com.rapc.app.network.WolSender
import com.rapc.app.remote.RemoteSessionManager
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.json.Json

class RapcViewModel(application: Application) : AndroidViewModel(application) {
    private val repo = PcRepository(application)
    private val api = RapcApiClient()
    private val json = Json { ignoreUnknownKeys = true }

    private val _profiles = MutableStateFlow(repo.loadAll())
    val profiles: StateFlow<List<PcProfile>> = _profiles.asStateFlow()

    private val _liveStatus = MutableStateFlow<Map<String, PcLiveStatus>>(emptyMap())
    val liveStatus: StateFlow<Map<String, PcLiveStatus>> = _liveStatus.asStateFlow()

    private val _activeRemotePc = MutableStateFlow<PcProfile?>(null)
    val activeRemotePc: StateFlow<PcProfile?> = _activeRemotePc.asStateFlow()

    private val _bannerMessage = MutableStateFlow<String?>(null)
    val bannerMessage: StateFlow<String?> = _bannerMessage.asStateFlow()

    val sessionManager = RemoteSessionManager(application) { pulledText ->
        _bannerMessage.value = "Pulled clipboard from PC (${pulledText.length} chars)"
    }
    val remoteState: StateFlow<RemoteSessionUiState> = sessionManager.state

    init {
        refreshAllStatuses()
    }

    fun clearBanner() {
        _bannerMessage.value = null
    }

    fun refreshAllStatuses() {
        val list = _profiles.value
        list.forEach { pc -> refreshStatus(pc) }
    }

    fun refreshStatus(pc: PcProfile) {
        viewModelScope.launch {
            val res = api.fetchStatus(pc)
            _liveStatus.update { current ->
                val updated = res.fold(
                    onSuccess = { (route, st) ->
                        PcLiveStatus(online = true, route = route, status = st, lastError = null)
                    },
                    onFailure = { err ->
                        PcLiveStatus(
                            online = false,
                            route = "Offline",
                            status = null,
                            lastError = err.message
                        )
                    }
                )
                current + (pc.id to updated)
            }
        }
    }

    fun pairFromQrString(rawQr: String) {
        viewModelScope.launch {
            val payload = runCatching {
                json.decodeFromString<PairingQrPayload>(rawQr.trim())
            }.getOrElse {
                _bannerMessage.value = "Invalid RA-PC QR code format"
                return@launch
            }
            if (payload.app != "rapc") {
                _bannerMessage.value = "QR code is not for RA-PC (app=${payload.app})"
                return@launch
            }

            _bannerMessage.value = "Pairing with ${payload.name}..."
            api.pairFromQr(payload).fold(
                onSuccess = { profile ->
                    _profiles.value = repo.upsert(profile)
                    _bannerMessage.value = "Paired securely with ${profile.name} (Pinned TLS 1.3)"
                    refreshStatus(profile)
                },
                onFailure = { err ->
                    _bannerMessage.value = "Pairing failed: ${err.message}"
                }
            )
        }
    }

    fun updateProfile(profile: PcProfile) {
        _profiles.value = repo.upsert(profile)
        refreshStatus(profile)
    }

    fun deleteProfile(profile: PcProfile) {
        if (_activeRemotePc.value?.id == profile.id) {
            exitRemoteSession()
        }
        RapcCrypto.deleteKeypair(profile.id)
        _profiles.value = repo.delete(profile.id)
        _bannerMessage.value = "Removed ${profile.name} and wiped hardware key"
    }

    fun connectRemote(
        activity: FragmentActivity,
        pc: PcProfile,
        preset: QualityPreset = QualityPreset.AUTO
    ) {
        viewModelScope.launch {
            if (pc.requireBiometricForRemote) {
                val ok = BiometricHelper.authenticate(
                    activity = activity,
                    title = "Unlock Remote Control",
                    subtitle = "Verify identity to control ${pc.name}"
                )
                if (!ok) {
                    _bannerMessage.value = "Biometric verification cancelled"
                    return@launch
                }
            }
            _activeRemotePc.value = pc
            sessionManager.connect(pc, preset)
        }
    }

    fun exitRemoteSession() {
        val pc = _activeRemotePc.value
        sessionManager.disconnect()
        _activeRemotePc.value = null
        if (pc != null) refreshStatus(pc)
    }

    fun wakePc(pc: PcProfile) {
        viewModelScope.launch {
            if (pc.macAddress.isBlank()) {
                _bannerMessage.value = "No MAC address configured for ${pc.name}"
                return@launch
            }
            WolSender.sendMagicPacket(pc.macAddress, pc.broadcastIp).fold(
                onSuccess = { _bannerMessage.value = "Sent Wake-on-LAN Magic Packet to ${pc.name}" },
                onFailure = { _bannerMessage.value = "WoL failed: ${it.message}" }
            )
        }
    }

    fun sendPowerAction(activity: FragmentActivity, pc: PcProfile, action: String) {
        viewModelScope.launch {
            val sensitive = action in setOf("shutdown", "force_shutdown", "restart", "restart_uefi")
            if (sensitive && pc.requireBiometricForPower) {
                val ok = BiometricHelper.authenticate(
                    activity = activity,
                    title = "Confirm PC Power Action",
                    subtitle = "Authenticate to $action ${pc.name}"
                )
                if (!ok) {
                    _bannerMessage.value = "Power action cancelled"
                    return@launch
                }
            }
            api.sendPowerAction(pc, action).fold(
                onSuccess = { (route, resp) ->
                    _bannerMessage.value = "${pc.name} ($route): ${resp.message}"
                    refreshStatus(pc)
                },
                onFailure = { err ->
                    _bannerMessage.value = "Power command failed: ${err.message}"
                }
            )
        }
    }

    fun kickSession(pc: PcProfile) {
        viewModelScope.launch {
            api.kickActiveSession(pc).fold(
                onSuccess = {
                    _bannerMessage.value = "Disconnected active remote session on ${pc.name}"
                    refreshStatus(pc)
                },
                onFailure = { err ->
                    _bannerMessage.value = "Kick failed: ${err.message}"
                }
            )
        }
    }

    override fun onCleared() {
        sessionManager.disconnect()
        super.onCleared()
    }
}
