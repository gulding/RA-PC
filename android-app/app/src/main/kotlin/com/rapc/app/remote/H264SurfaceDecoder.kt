package com.rapc.app.remote

import android.media.MediaCodec
import android.media.MediaFormat
import android.os.Build
import android.util.Log
import android.view.Surface
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/**
 * Hardware-accelerated low-latency H.264 Annex-B decoder rendering zero-copy straight to a SurfaceView.
 * Automatically reconfigures on dynamic resolution changes and waits for an IDR keyframe before feeding
 * inter-frames to prevent visual corruption.
 */
class H264SurfaceDecoder(
    private val onNeedKeyframe: () -> Unit
) {
    private val lock = ReentrantLock()
    private var surface: Surface? = null
    private var codec: MediaCodec? = null
    private var configuredWidth: Int = 0
    private var configuredHeight: Int = 0
    private var waitingForKeyframe: Boolean = true
    private var drainThread: Thread? = null

    @Volatile
    private var running: Boolean = false

    fun attachSurface(newSurface: Surface?) {
        lock.withLock {
            surface = newSurface
            releaseCodecLocked()
            waitingForKeyframe = true
        }
        if (newSurface != null) {
            onNeedKeyframe()
        }
    }

    fun submitFrame(
        ptsUs: Long,
        width: Int,
        height: Int,
        isKeyframe: Boolean,
        nalBytes: ByteArray
    ) {
        lock.withLock {
            val activeSurface = surface ?: return
            if (!activeSurface.isValid) return

            if (codec == null || width != configuredWidth || height != configuredHeight) {
                if (!isKeyframe) {
                    waitingForKeyframe = true
                    onNeedKeyframe()
                    return
                }
                if (!configureCodecLocked(activeSurface, width, height)) {
                    return
                }
            }

            if (waitingForKeyframe) {
                if (!isKeyframe) return
                waitingForKeyframe = false
            }

            val mc = codec ?: return
            try {
                val inputIdx = mc.dequeueInputBuffer(8_000)
                if (inputIdx >= 0) {
                    val buf = mc.getInputBuffer(inputIdx) ?: return
                    buf.clear()
                    if (nalBytes.size > buf.capacity()) {
                        Log.w(TAG, "Frame (${nalBytes.size}B) exceeds MediaCodec buffer (${buf.capacity()}B)")
                        mc.queueInputBuffer(inputIdx, 0, 0, ptsUs, 0)
                        return
                    }
                    buf.put(nalBytes)
                    val flags = if (isKeyframe) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0
                    mc.queueInputBuffer(inputIdx, 0, nalBytes.size, ptsUs, flags)
                }
            } catch (e: Exception) {
                Log.w(TAG, "MediaCodec submit failed, resetting decoder: ${e.message}")
                releaseCodecLocked()
                waitingForKeyframe = true
                onNeedKeyframe()
            }
        }
    }

    private fun configureCodecLocked(targetSurface: Surface, width: Int, height: Int): Boolean {
        releaseCodecLocked()
        // Try realtime low-latency DSP tuning first; fall back cleanly if an OEM decoder rejects KEY_OPERATING_RATE
        val attempts = listOf(true, false)
        for (aggressiveLowLatency in attempts) {
            try {
                val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, width, height)
                format.setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, width * height)
                format.setInteger(MediaFormat.KEY_PRIORITY, 0) // Realtime priority
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                    format.setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                }
                if (aggressiveLowLatency) {
                    format.setInteger(MediaFormat.KEY_OPERATING_RATE, Short.MAX_VALUE.toInt())
                }
                val mc = MediaCodec.createDecoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
                mc.configure(format, targetSurface, null, 0)
                mc.start()
                codec = mc
                configuredWidth = width
                configuredHeight = height
                running = true

                val t = Thread({ drainLoop(mc) }, "rapc-h264-drain")
                t.priority = Thread.MAX_PRIORITY
                t.start()
                drainThread = t
                Log.i(TAG, "Configured realtime hardware H.264 MediaCodec ${width}x${height} (maxClock=$aggressiveLowLatency)")
                return true
            } catch (e: Exception) {
                Log.w(TAG, "MediaCodec configure (maxClock=$aggressiveLowLatency) failed: ${e.message}")
                releaseCodecLocked()
            }
        }
        return false
    }

    private fun drainLoop(mc: MediaCodec) {
        val info = MediaCodec.BufferInfo()
        while (running) {
            try {
                val outIdx = mc.dequeueOutputBuffer(info, 8_000)
                if (outIdx >= 0) {
                    mc.releaseOutputBuffer(outIdx, true)
                }
            } catch (_: IllegalStateException) {
                break
            } catch (_: Exception) {
                break
            }
        }
    }

    private fun releaseCodecLocked() {
        running = false
        val oldThread = drainThread
        drainThread = null
        val oldCodec = codec
        codec = null
        configuredWidth = 0
        configuredHeight = 0
        runCatching { oldCodec?.stop() }
        runCatching { oldCodec?.release() }
        runCatching { oldThread?.join(200) }
    }

    fun release() {
        lock.withLock {
            surface = null
            releaseCodecLocked()
        }
    }

    companion object {
        private const val TAG = "H264SurfaceDecoder"
    }
}
