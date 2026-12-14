package com.fivekd.app

import org.junit.Assert.assertEquals
import org.junit.Test

class ShareIntentUrlTest {

    @Test
    fun `extracts url from surrounding share title`() {
        assertEquals(
            "https://kick.com/xqc/videos/abc-123",
            extractSharedUrl("Watch xQc on Kick: https://kick.com/xqc/videos/abc-123")
        )
    }

    @Test
    fun `strips trailing punctuation around shared url`() {
        assertEquals(
            "https://kick.com/xqc/clips/abc",
            extractSharedUrl("\"Check this: https://kick.com/xqc/clips/abc\".")
        )
        assertEquals(
            "https://kick.com/xqc",
            extractSharedUrl("(https://kick.com/xqc)!")
        )
        assertEquals(
            "https://kick.com/xqc",
            extractSharedUrl("https://kick.com/xqc'")
        )
    }

    @Test
    fun `keeps query string and strips separator punctuation`() {
        assertEquals(
            "https://kick.com/a?b=1",
            extractSharedUrl("https://kick.com/a?b=1, enjoy")
        )
    }

    @Test
    fun `leaves text without url unchanged`() {
        assertEquals("no link here", extractSharedUrl("no link here"))
    }
}
