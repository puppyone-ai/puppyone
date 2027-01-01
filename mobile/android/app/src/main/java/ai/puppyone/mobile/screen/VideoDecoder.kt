package ai.puppyone.mobile.screen

import android.graphics.Bitmap
import android.media.Image
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import uniffi.po_mobile.VideoOutput
import uniffi.po_mobile.VideoSize

/** MediaCodec consumes ordered Annex B access units; never reinterpret a delta as a complete image. */
internal class VideoDecoder(private val present: (ULong, Bitmap) -> Unit) : VideoOutput, AutoCloseable {
    private val converter = Yuv420Converter()
    private var codec: MediaCodec? = null
    private var presented = false
    private var run = 0uL
    private var closed = false

    @Synchronized override fun close() {
        closed = true
        codec?.release()
        codec = null
    }

    @Synchronized override fun decode(data: ByteArray, generation: ULong): VideoSize? {
        if (closed || generation < run) return null
        return runCatching {
            if (run != generation) {
                codec?.release()
                codec = null
                run = generation
            }
            val decoder = codec ?: MediaCodec.createDecoderByType(MediaFormat.MIMETYPE_VIDEO_AVC).also {
                codec = it
                presented = false
                // Bootstrap the codec. Annex B carries the actual dimensions,
                // including portrait and Retina images, in its parameter sets.
                val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, 1920, 1080)
                val caps = it.codecInfo.getCapabilitiesForType(MediaFormat.MIMETYPE_VIDEO_AVC)
                if (caps.isFeatureSupported(MediaCodecInfo.CodecCapabilities.FEATURE_LowLatency)) {
                    format.setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                }
                format.setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatYUV420Flexible)
                it.configure(format, null, null, 0)
                it.start()
            }
            // If an input buffer is lost the next delta cannot be trusted.
            // A failed decode requests a new key frame through Server Access.
            val index = decoder.dequeueInputBuffer(10_000)
            check(index >= 0)
            checkNotNull(decoder.getInputBuffer(index)).put(data)
            decoder.queueInputBuffer(index, 0, data.size, System.nanoTime() / 1000, 0)
            val info = MediaCodec.BufferInfo()
            val waitUs = if (presented) 8_000L else 50_000L
            var out = decoder.dequeueOutputBuffer(info, waitUs)
            while (out == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                out = decoder.dequeueOutputBuffer(info, waitUs)
            }
            if (out < 0) return null
            // Consume all references, but only convert the latest ready picture.
            try {
                while (true) {
                    val newer = decoder.dequeueOutputBuffer(info, 0)
                    if (newer < 0) break
                    decoder.releaseOutputBuffer(out, false)
                    out = newer
                }
                val output = decoder.getOutputFormat(out)
                val image = decoder.getOutputImage(out) ?: return null
                val bitmap = image.use { it.toBitmap(output) }
                present(generation, bitmap)
                presented = true
                VideoSize(bitmap.width.toUInt(), bitmap.height.toUInt())
            } finally { decoder.releaseOutputBuffer(out, false) }
        }.getOrElse {
            codec?.release()
            codec = null
            null
        }
    }

    private fun Image.toBitmap(format: MediaFormat): Bitmap {
        val rect = cropRect
        val (y, u, v) = planes
        val full = format.getInteger(MediaFormat.KEY_COLOR_RANGE, 0) == MediaFormat.COLOR_RANGE_FULL
        val matrix = when (format.getInteger(MediaFormat.KEY_COLOR_STANDARD, 0)) {
            MediaFormat.COLOR_STANDARD_BT709 -> if (full) YuvMatrix.BT709_FULL else YuvMatrix.BT709
            MediaFormat.COLOR_STANDARD_BT2020 -> if (full) YuvMatrix.BT2020_FULL else YuvMatrix.BT2020
            else -> if (full) YuvMatrix.BT601_FULL else YuvMatrix.BT601
        }
        fun Image.Plane.source() = YuvPlane(buffer, rowStride, pixelStride)
        val pixels = converter.convert(
            rect.left, rect.top, rect.width(), rect.height(),
            y.source(), u.source(), v.source(), matrix,
        )
        // createBitmap takes an immutable snapshot before the next frame reuses the array.
        return Bitmap.createBitmap(pixels, rect.width(), rect.height(), Bitmap.Config.ARGB_8888)
    }
}
