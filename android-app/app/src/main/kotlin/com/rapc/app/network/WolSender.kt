package com.rapc.app.network

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress

object WolSender {
    fun parseMac(mac: String): ByteArray {
        val cleaned = mac.filter { it.isDigit() || it.lowercaseChar() in 'a'..'f' }
        require(cleaned.length == 12) { "Invalid MAC address: $mac" }
        return ByteArray(6) { idx ->
            cleaned.substring(idx * 2, idx * 2 + 2).toInt(16).toByte()
        }
    }

    fun buildMagicPacket(mac: String): ByteArray {
        val macBytes = parseMac(mac)
        val packet = ByteArray(102)
        for (i in 0 until 6) packet[i] = 0xFF.toByte()
        for (rep in 0 until 16) {
            System.arraycopy(macBytes, 0, packet, 6 + rep * 6, 6)
        }
        return packet
    }

    suspend fun sendMagicPacket(
        mac: String,
        broadcastIp: String,
        port: Int = 9
    ): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            val payload = buildMagicPacket(mac)
            val target = InetAddress.getByName(broadcastIp.ifBlank { "255.255.255.255" })
            DatagramSocket().use { socket ->
                socket.broadcast = true
                // Send 3 packets spaced slightly apart for reliable NIC wake on Wi-Fi
                repeat(3) {
                    val pkt = DatagramPacket(payload, payload.size, target, port)
                    socket.send(pkt)
                    Thread.sleep(30)
                }
            }
        }
    }
}
