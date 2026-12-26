package ai.puppyone.mobile.ui

import android.graphics.Bitmap
import android.media.Image
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import uniffi.po_mobile.VideoOutput
import uniffi.po_mobile.VideoSize

/** MediaCodec consumes ordered Annex B access units; never reinterpret a delta as a complete image. */
internal class VideoDecoder(private val present: (ULong, Bitmap) -> Unit) : VideoOutput, AutoCloseable {
    private var codec: MediaCodec? = null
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
                val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, 1920, 1080)
                format.setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatYUV420Flexible)
                it.configure(format, null, null, 0)
                it.start()
            }
            val index = decoder.dequeueInputBuffer(10000)
            if (index >= 0) {
                decoder.getInputBuffer(index)!!.put(data)
                decoder.queueInputBuffer(index, 0, data.size, System.nanoTime() / 1000, 0)
            }
            val info = MediaCodec.BufferInfo()
            var out = decoder.dequeueOutputBuffer(info, 4000)
            if (out == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) out = decoder.dequeueOutputBuffer(info, 4000)
            if (out < 0) return null
            try {
                val image = decoder.getOutputImage(out) ?: return null
                val bitmap = image.use { it.toBitmap() }
                present(generation, bitmap)
                VideoSize(bitmap.width.toUInt(), bitmap.height.toUInt())
            } finally { decoder.releaseOutputBuffer(out, false) }
        }.getOrElse {
            codec?.release()
            codec = null
            null
        }
    }

    private fun Image.toBitmap(): Bitmap {
        val rect = cropRect
        val width = rect.width()
        val height = rect.height()
        val (y, u, v) = planes
        val pixels = IntArray(width * height)
        fun Image.Plane.at(x: Int, row: Int) = buffer.get(buffer.position() + row * rowStride + x * pixelStride).toInt() and 255
        for (j in 0 until height) for (i in 0 until width) {
            val x = rect.left + i
            val row = rect.top + j
            val luma = 298 * (y.at(x, row) - 16) + 128
            val cb = u.at(x / 2, row / 2) - 128
            val cr = v.at(x / 2, row / 2) - 128
            val red = ((luma + 409 * cr) shr 8).coerceIn(0, 255)
            val green = ((luma - 100 * cb - 208 * cr) shr 8).coerceIn(0, 255)
            val blue = ((luma + 516 * cb) shr 8).coerceIn(0, 255)
            pixels[j * width + i] = (255 shl 24) or (red shl 16) or (green shl 8) or blue
        }
        return Bitmap.createBitmap(pixels, width, height, Bitmap.Config.ARGB_8888)
    }
}
