package com.rapc.app.network

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import com.rapc.app.model.QualityPreset

data class ResolvedStreamProfile(
    val width: Int,
    val height: Int,
    val fps: Int,
    val bitrateKbps: Int,
    val summary: String,
    val isWifi: Boolean
)

/**
 * Inspects active Android transport (Wi-Fi / Ethernet vs 4G / 5G Cellular) so Smart Auto
 * automatically picks Best Quality on Wi-Fi (1080p @ 90fps) and Adaptive on 4G/5G (720p @ 60fps).
 */
class NetworkQualityMonitor(context: Context) {
    private val cm = context.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager

    fun isOnWifiOrEthernet(): Boolean {
        val network = cm.activeNetwork ?: return false
        val caps = cm.getNetworkCapabilities(network) ?: return false
        return caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) ||
            caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)
    }

    fun resolve(preset: QualityPreset): ResolvedStreamProfile {
        val wifi = isOnWifiOrEthernet()
        return when (preset) {
            QualityPreset.SMART_AUTO -> {
                if (wifi) {
                    ResolvedStreamProfile(
                        width = 1920,
                        height = 1080,
                        fps = 90,
                        bitrateKbps = 18_000,
                        summary = "Wi-Fi → Best (1080p 90fps)",
                        isWifi = true
                    )
                } else {
                    ResolvedStreamProfile(
                        width = 1280,
                        height = 720,
                        fps = 60,
                        bitrateKbps = 4_500,
                        summary = "4G/5G → Adaptive (720p 60fps)",
                        isWifi = false
                    )
                }
            }
            else -> ResolvedStreamProfile(
                width = preset.maxWidth,
                height = preset.maxHeight,
                fps = preset.fps,
                bitrateKbps = preset.bitrateKbps,
                summary = preset.label,
                isWifi = wifi
            )
        }
    }

    fun registerChangeListener(onNetworkChanged: (isWifi: Boolean) -> Unit): ConnectivityManager.NetworkCallback? {
        val cb = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                onNetworkChanged(isOnWifiOrEthernet())
            }

            override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) {
                val wifi = caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) ||
                    caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)
                onNetworkChanged(wifi)
            }

            override fun onLost(network: Network) {
                onNetworkChanged(isOnWifiOrEthernet())
            }
        }
        return runCatching {
            cm.registerDefaultNetworkCallback(cb)
            cb
        }.getOrNull()
    }

    fun unregisterChangeListener(cb: ConnectivityManager.NetworkCallback?) {
        if (cb != null) {
            runCatching { cm.unregisterNetworkCallback(cb) }
        }
    }
}
