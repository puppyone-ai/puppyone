package ai.puppyone.mobile.screen

import java.nio.ByteBuffer

/** Integer YUV-to-RGB coefficients scaled by 256. Full-range screens keep their black level. */
internal enum class YuvMatrix(
    val black: Int, val scale: Int,
    val redV: Int, val greenU: Int, val greenV: Int, val blueU: Int,
) {
    BT601(16, 298, 409, 100, 208, 516),
    BT601_FULL(0, 256, 359, 88, 183, 454),
    BT709(16, 298, 459, 55, 136, 541),
    BT709_FULL(0, 256, 403, 48, 120, 475),
    BT2020(16, 298, 430, 48, 167, 548),
    BT2020_FULL(0, 256, 377, 42, 146, 482),
}

/** A plane can start at a nonzero position. The last row need not include its padding. */
internal class YuvPlane(val source: ByteBuffer, val rowStride: Int, val pixelStride: Int) {
    fun readInto(previous: ByteArray, right: Int, bottom: Int): ByteArray {
        require(rowStride > 0 && pixelStride > 0)
        val row = (right - 1L) * pixelStride + 1
        val bytes = (bottom - 1L) * rowStride + row
        // Never read stale bytes from a longer previous frame.
        require(row <= rowStride && bytes in 1..source.remaining().toLong())
        val size = bytes.toInt()
        val array = if (previous.size < size) ByteArray(size) else previous
        source.duplicate().get(array, 0, size)
        return array
    }
}

/**
 * Serial scratch storage, owned by one MediaCodec. Avoid calling Android's
 * Image.Plane accessors or doing a direct-buffer read for each color sample.
 * The returned array is valid only until the next call.
 */
internal class Yuv420Converter {
    private var luminance = ByteArray(0)
    private var chromaU = ByteArray(0)
    private var chromaV = ByteArray(0)
    private var colors = IntArray(0)

    fun convert(
        left: Int, top: Int, width: Int, height: Int,
        y: YuvPlane, u: YuvPlane, v: YuvPlane, matrix: YuvMatrix,
    ): IntArray {
        require(left >= 0 && top >= 0 && width > 0 && height > 0)
        val right = Math.addExact(left, width)
        val bottom = Math.addExact(top, height)
        val count = Math.multiplyExact(width, height)
        val uvRight = (right - 1) / 2 + 1
        val uvBottom = (bottom - 1) / 2 + 1
        luminance = y.readInto(luminance, right, bottom)
        chromaU = u.readInto(chromaU, uvRight, uvBottom)
        chromaV = v.readInto(chromaV, uvRight, uvBottom)
        if (colors.size < count) colors = IntArray(count)
        val pixels = colors
        val yBytes = luminance
        val uBytes = chromaU
        val vBytes = chromaV
        val yStep = y.pixelStride
        val uStep = u.pixelStride
        val vStep = v.pixelStride
        val black = matrix.black
        val scale = matrix.scale
        val redV = matrix.redV
        val greenU = matrix.greenU
        val greenV = matrix.greenV
        val blueU = matrix.blueU
        var dst = 0
        for (row in top until bottom) {
            val yStart = row * y.rowStride
            val uStart = (row / 2) * u.rowStride
            val vStart = (row / 2) * v.rowStride
            for (x in left until right) {
                val luma = scale * ((yBytes[yStart + x * yStep].toInt() and 255) - black) + 128
                val cb = (uBytes[uStart + x / 2 * uStep].toInt() and 255) - 128
                val cr = (vBytes[vStart + x / 2 * vStep].toInt() and 255) - 128
                val red = ((luma + redV * cr) shr 8).coerceIn(0, 255)
                val green = ((luma - greenU * cb - greenV * cr) shr 8).coerceIn(0, 255)
                val blue = ((luma + blueU * cb) shr 8).coerceIn(0, 255)
                pixels[dst++] = (255 shl 24) or (red shl 16) or (green shl 8) or blue
            }
        }
        return pixels
    }
}
