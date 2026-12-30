package ai.puppyone.mobile

import ai.puppyone.mobile.screen.VideoDecoder
import androidx.test.ext.junit.runners.AndroidJUnit4
import java.util.Base64
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class VideoDecoderTest {
    // Self-generated, flat grey, full-range H.264 baseline. Use the four-byte
    // NAL prefixes produced by Client's RTP depacketizer for SPS, PPS and IDR.
    private val landscape = Base64.getDecoder().decode("AAAAAWdCwArcMEbAWyAAAAMAIAAAAwBR4kTwAAAAAWjOD8gAAAABZYiEBL///w9FAAEaXycnJycnJycnJycnXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXgA==")
    private val portrait = Base64.getDecoder().decode("AAAAAWdCwArcIGbAWyAAAAMAIAAAAwBR4kTwAAAAAWjOD8gAAAABZYiEBL///w9FAAEaXycnJycnJyddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddeA")

    @Test fun mediaCodecSwitchesOrientationAndRejectsSupersededPictures() {
        var shown: Triple<ULong, Int, Int>? = null
        val output = VideoDecoder { generation, picture ->
            shown = Triple(generation, picture.width, picture.height)
        }
        try {
            for ((index, data) in listOf(landscape, portrait).withIndex()) {
                val generation = index.toULong() + 1uL
                // Some MediaCodec implementations buffer the first reference.
                for (i in 1..10) if (output.decode(data, generation) != null) break
                assertEquals(if (index == 0) Triple(1uL, 192, 128) else Triple(2uL, 128, 192), shown)
            }
            assertNull(output.decode(landscape, 1uL))
            assertEquals(Triple(2uL, 128, 192), shown)
        } finally {
            output.close()
        }
        assertNull(output.decode(landscape, 3uL))
    }
}
