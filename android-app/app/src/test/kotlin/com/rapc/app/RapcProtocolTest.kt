package com.rapc.app

import com.rapc.app.crypto.RapcCrypto
import com.rapc.app.model.PairingQrPayload
import com.rapc.app.network.WolSender
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RapcProtocolTest {
    @Test
    fun canonicalPayloadMatchesRustProtocolSpec() {
        val payload = RapcCrypto.buildHttpCanonicalPayload(
            method = "post",
            pathAndQuery = "/api/v1/power",
            timestamp = 1765890000L,
            nonce = "test-nonce-1234",
            body = ByteArray(0)
        )
        val expected = "POST\n/api/v1/power\n1765890000\ntest-nonce-1234\ne3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        assertEquals(expected, String(payload, Charsets.UTF_8))
    }

    @Test
    fun constantTimeEqualsWorks() {
        val a = "abcdef0123".toByteArray()
        val b = "abcdef0123".toByteArray()
        val c = "abcdef0124".toByteArray()
        assertTrue(RapcCrypto.constantTimeEquals(a, b))
        assertFalse(RapcCrypto.constantTimeEquals(a, c))
    }

    @Test
    fun wolMagicPacketBytesAreValid() {
        val pkt = WolSender.buildMagicPacket("AA:BB:CC:DD:EE:FF")
        assertEquals(102, pkt.size)
        for (i in 0 until 6) assertEquals(0xFF.toByte(), pkt[i])
        assertEquals(0xAA.toByte(), pkt[6])
        assertEquals(0xFF.toByte(), pkt[11])
        assertEquals(0xFF.toByte(), pkt[101])
    }

    private val testJson = Json { ignoreUnknownKeys = true }

    @Test
    fun qrPayloadDecodesCleanly() {
        val raw = """{"v":1,"app":"rapc","name":"MY-PC","host":"192.168.1.50","wan":"100.64.0.10","iroh":"0123456789abcdef","port":51830,"qport":51832,"mac":"AA:BB:CC:DD:EE:FF","bcast":"192.168.1.255","fp":"deadbeef","tok":"12345678"}"""
        val qr = testJson.decodeFromString<PairingQrPayload>(raw)
        assertEquals("rapc", qr.app)
        assertEquals("100.64.0.10", qr.wan)
        assertEquals("0123456789abcdef", qr.iroh)
        assertEquals(51832, qr.qport)
    }
}
