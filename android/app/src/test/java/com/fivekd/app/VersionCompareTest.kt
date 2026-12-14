package com.fivekd.app

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VersionCompareTest {

    @Test
    fun `prerelease tags sort older than the matching stable release`() {
        assertFalse(isNewerVersion("v2.0.0-beta.1", "v2.0.0"))
        assertFalse(isNewerVersion("2.0.0-rc1", "2.0.0"))
        assertTrue(isNewerVersion("v2.0.0", "v2.0.0-beta.1"))
        assertTrue(isNewerVersion("v2.0.0", "2.0.0-rc1"))
    }

    @Test
    fun `leading and trailing v are both stripped`() {
        assertTrue(isNewerVersion("2.3v", "2.2"))
        assertTrue(isNewerVersion("v2.3v", "v2.2"))
        assertFalse(isNewerVersion("2.2v", "2.3"))
        assertTrue(isNewerVersion("v2.0.0-beta.1v", "v1.9.9"))
    }

    @Test
    fun `numeric comparison still works for plain releases`() {
        assertTrue(isNewerVersion("v2.10.0", "2.9.9"))
        assertFalse(isNewerVersion("v2.2", "2.2.0"))
        assertFalse(isNewerVersion("2.2.0", "2.2.0"))
        assertTrue(isNewerVersion("2.3.1", "2.3"))
    }

    @Test
    fun `prerelease ordering compares identifiers`() {
        assertTrue(isNewerVersion("v2.0.0-rc.2", "v2.0.0-rc.1"))
        assertFalse(isNewerVersion("v2.0.0-beta.9", "v2.0.0-beta.10"))
        assertTrue(isNewerVersion("v2.0.0-beta.10", "v2.0.0-beta.9"))
        assertFalse(isNewerVersion("v2.0.0-beta.1", "v2.0.0-beta.1"))
        assertTrue(isNewerVersion("v2.1.0-beta.1", "v2.0.0"))
    }
}
