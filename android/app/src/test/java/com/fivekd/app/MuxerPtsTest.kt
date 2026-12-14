package com.fivekd.app

import org.junit.Assert.assertEquals
import org.junit.Test

class MuxerPtsTest {

    @Test
    fun `all tracks are rebased on the earliest sample`() {
        assertEquals(100_000L, DownloadRepository.muxerPts(1_000_000L, 900_000L, isAudio = false, prevAudioPts = null))
        assertEquals(100_000L, DownloadRepository.muxerPts(1_000_000L, 900_000L, isAudio = true, prevAudioPts = null))
    }

    @Test
    fun `early samples clamp to zero, never negative`() {
        assertEquals(0L, DownloadRepository.muxerPts(500L, 900L, isAudio = false, prevAudioPts = null))
    }

    @Test
    fun `video keeps out-of-order presentation timestamps`() {
        val later = DownloadRepository.muxerPts(5_000L, 1_000L, isAudio = false, prevAudioPts = 4_000L)
        val earlier = DownloadRepository.muxerPts(4_000L, 1_000L, isAudio = false, prevAudioPts = later)
        assertEquals(4_000L, later)
        assertEquals(3_000L, earlier)
    }

    @Test
    fun `audio duplicate timestamps become strictly increasing`() {
        val first = DownloadRepository.muxerPts(7_000L, 0L, isAudio = true, prevAudioPts = null)
        val duplicate = DownloadRepository.muxerPts(7_000L, 0L, isAudio = true, prevAudioPts = first)
        assertEquals(7_000L, first)
        assertEquals(7_001L, duplicate)
    }

    @Test
    fun `audio going backwards is clamped forward`() {
        assertEquals(9_001L, DownloadRepository.muxerPts(8_000L, 0L, isAudio = true, prevAudioPts = 9_000L))
    }
}
