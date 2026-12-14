package com.fivekd.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SanitizeFilenameTest {

    @Test
    fun `keeps unicode letters and digits`() {
        assertEquals("فيديو_قطعة ١٢٣", DownloadRepository.sanitizeFilename("فيديو_قطعة ١٢٣"))
        assertEquals("ストリーム_2024", DownloadRepository.sanitizeFilename("ストリーム_2024"))
        assertEquals("Привет мир", DownloadRepository.sanitizeFilename("Привет мир"))
    }

    @Test
    fun `strips path-unsafe and control characters`() {
        val cleaned = DownloadRepository.sanitizeFilename("a/b\\c:d*e?f\"g<h>i|j\nk")
        assertEquals("a_b_c_d_e_f_g_h_i_j_k", cleaned)
    }

    @Test
    fun `escapes windows reserved names`() {
        assertEquals("_CON", DownloadRepository.sanitizeFilename("CON"))
        assertEquals("_con.mp4", DownloadRepository.sanitizeFilename("con.mp4"))
        assertEquals("_LPT1", DownloadRepository.sanitizeFilename("LPT1"))
        assertFalse(DownloadRepository.sanitizeFilename("NUL") == "NUL")
    }

    @Test
    fun `trims trailing dots and falls back for empty names`() {
        assertEquals("Kick VOD", DownloadRepository.sanitizeFilename("  Kick VOD...  "))
        assertTrue(DownloadRepository.sanitizeFilename("   ").startsWith("kick_vod_"))
    }

    @Test
    fun `caps length at 80 characters`() {
        assertEquals(80, DownloadRepository.sanitizeFilename("x".repeat(200)).length)
    }
}
