package ai.puppyone.mobile

import ai.puppyone.mobile.screen.Yuv420Converter
import ai.puppyone.mobile.screen.YuvMatrix
import ai.puppyone.mobile.screen.YuvPlane
import java.nio.ByteBuffer
import org.junit.Assert.*
import org.junit.Test

class Yuv420Test {
    private val converter = Yuv420Converter()

    private fun sample(value: Int) = YuvPlane(ByteBuffer.wrap(byteArrayOf(value.toByte())), 1, 1)

    @Test fun fullAndLimitedRangeUseTheirOwnBlackAndWhiteLevels() {
        fun grey(value: Int, matrix: YuvMatrix) =
            converter.convert(0, 0, 1, 1, sample(value), sample(128), sample(128), matrix)[0]
        for (matrix in YuvMatrix.entries) {
            val full = matrix.black == 0
            assertEquals(0xff000000.toInt(), grey(if (full) 0 else 16, matrix))
            assertEquals(0xffffffff.toInt(), grey(if (full) 255 else 235, matrix))
            assertEquals(if (full) 0xff404040.toInt() else 0xff383838.toInt(), grey(64, matrix))
        }
    }

    @Test fun oddCropHonorsPlaneOffsetsPaddingAndInterleavedChroma() {
        // 4 x 3, two bytes of luma padding, no trailing padding in the last row.
        val y = ByteBuffer.allocateDirect(17).apply {
            put(0)
            repeat(16) { put(64) }
            flip()
            position(1)
        }
        // Cb = 128. The top-right sample has Cr = 255, bottom-left has Cr = 0.
        val uv = ByteBuffer.wrap(byteArrayOf(-128, -128, -128, -1, 7, -128, 0, -128, -128))
        val v = uv.duplicate().apply { position(1) }
        val pixels = converter.convert(
            1, 1, 3, 2, YuvPlane(y, 6, 1), YuvPlane(uv, 5, 2), YuvPlane(v, 5, 2),
            YuvMatrix.BT601_FULL,
        )
        assertEquals(1, y.position())
        assertEquals(1, v.position())
        assertEquals(0xff404040.toInt(), pixels[0])
        assertEquals(0xfff20040.toInt(), pixels[1])
        assertEquals(pixels[1], pixels[2])
        assertEquals(0xff009c40.toInt(), pixels[3])
        assertEquals(pixels[0], pixels[4])
        assertEquals(pixels[0], pixels[5])
    }

    @Test fun truncatedReplacementNeverReadsAByteLeftByThePreviousFrame() {
        val luma = ByteBuffer.wrap(byteArrayOf(0, -1))
        val chroma = sample(128)
        fun next() = converter.convert(0, 0, 2, 1, YuvPlane(luma, 2, 1), chroma, chroma, YuvMatrix.BT709_FULL)
        assertEquals(-1, next()[1])
        luma.limit(1)
        assertThrows(IllegalArgumentException::class.java) { next() }
    }
}
