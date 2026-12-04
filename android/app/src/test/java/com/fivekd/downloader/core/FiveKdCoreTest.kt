package com.fivekd.downloader.core

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class FiveKdCoreTest {

    @Test
    fun parseKickUrl_handlesVodClipAndDirectShapes() {
        assertEquals(
            KickExtractor.ParsedKickUrl.Vod("xqc", "01932456-789a-7bcd-ef01-23456789abcd"),
            KickExtractor.parseKickUrl("https://kick.com/xqc/videos/01932456-789a-7bcd-ef01-23456789abcd"),
        )
        assertEquals(
            KickExtractor.ParsedKickUrl.Vod("", "01932456-789a-7bcd-ef01-23456789abcd"),
            KickExtractor.parseKickUrl("https://kick.com/video/01932456-789a-7bcd-ef01-23456789abcd?t=120"),
        )
        assertEquals(
            KickExtractor.ParsedKickUrl.Clip("xqc", "clip_01JABCDEF123456"),
            KickExtractor.parseKickUrl("https://kick.com/xqc/clips/clip_01JABCDEF123456"),
        )
        assertEquals(
            KickExtractor.ParsedKickUrl.Clip("xqc", "clip_999"),
            KickExtractor.parseKickUrl("https://kick.com/xqc?clip=clip_999"),
        )
        assertEquals(
            KickExtractor.ParsedKickUrl.DirectMedia("https://stream.kick.com/ivs/master.m3u8", false),
            KickExtractor.parseKickUrl("https://stream.kick.com/ivs/master.m3u8"),
        )
        assertEquals(
            KickExtractor.ParsedKickUrl.DirectMedia("https://clips.kick.com/clip.mp4", true),
            KickExtractor.parseKickUrl("https://clips.kick.com/clip.mp4"),
        )
        assertEquals(
            KickExtractor.ParsedKickUrl.Unknown,
            KickExtractor.parseKickUrl("https://example.com/not-kick"),
        )
    }

    @Test
    fun parseKickUtc_andUuidTimestamp_matchExpected() {
        val epoch = KickExtractor.parseKickUtc("1970-01-01 00:00:00")
        assertNotNull(epoch)
        assertEquals(0L, epoch!!.timestampMs)
        assertEquals("1970/1/1/0/0", epoch.ivsTimePath())

        val dt = KickExtractor.parseKickUtc("2026-11-13 04:48:06")
        assertNotNull(dt)
        assertEquals("2026/11/13/4/48", dt!!.ivsTimePath())

        val iso = KickExtractor.parseKickUtc("2026-11-13T04:48:07.000000Z")
        assertNotNull(iso)
        assertEquals(1000L, iso!!.timestampMs - dt.timestampMs)

        assertNull(KickExtractor.parseKickUtc("2026-13-01 00:00:00"))
        assertNull(KickExtractor.parseKickUtc("bad-timestamp"))

        assertTrue(KickExtractor.uuidPrefixTimestampMs("01932456-789a-7bcd-ef01-23456789abcd") > 0L)
    }

    @Test
    fun sanitizeFilename_guardsReservedAndForbiddenChars() {
        assertEquals(
            "Stream Part 1 2 Live Test end",
            KickExtractor.sanitizeFilename("Stream: Part 1 / 2 * <Live>? \"Test\" | \\end\n", "fallback"),
        )
        assertEquals("channel_VOD", KickExtractor.sanitizeFilename("   ...  ", "channel_VOD"))
        assertEquals("Kick_VOD", KickExtractor.sanitizeFilename("CON", "fallback"))
        assertEquals(150, KickExtractor.sanitizeFilename("a".repeat(220), "fallback").length)
    }

    @Test
    fun trustedKickStreamUrl_enforcesHttpsAllowlist() {
        assertTrue(KickExtractor.isTrustedKickStreamUrl("https://stream.kick.com/ivs/v1/master.m3u8"))
        assertTrue(KickExtractor.isTrustedKickStreamUrl("https://d123.cloudfront.net/clip.mp4"))
        assertTrue(KickExtractor.isTrustedKickStreamUrl("https://abc.live-video.net/master.m3u8"))
        assertFalse(KickExtractor.isTrustedKickStreamUrl("http://stream.kick.com/master.m3u8"))
        assertFalse(KickExtractor.isTrustedKickStreamUrl("https://evil.com/kick.com/master.m3u8"))
    }

    @Test
    fun kickExtractor_collectsNestedThumbnailsSourcesAndThumbIds() {
        val vod = JSONObject(
            """
            {
              "thumbnail": {
                "src": "https://files.kick.com/images/custom-banner.jpg",
                "responsive": "https://images.kick.com/video_thumbnails/DsuAwCgUc9Bh/3aT94dU19iXQ/1080.webp 1920w, https://images.kick.com/video_thumbnails/DsuAwCgUc9Bh/3aT94dU19iXQ/720.webp 1280w"
              },
              "livestream": {
                "source": "https://stream.kick.com/ivs/v1/196233775518/DsuAwCgUc9Bh/2026/12/3/1/27/3aT94dU19iXQ/media/hls/master.m3u8"
              }
            }
            """.trimIndent()
        )
        val thumbs = KickExtractor.collectThumbnailUrls(vod)
        assertTrue(thumbs.any { it.contains("video_thumbnails/DsuAwCgUc9Bh/3aT94dU19iXQ") })
        assertEquals(
            "DsuAwCgUc9Bh" to "3aT94dU19iXQ",
            thumbs.firstNotNullOfOrNull(KickExtractor::extractThumbIds),
        )
        assertEquals(
            "DsuAwCgUc9Bh" to "3aT94dU19iXQ",
            KickExtractor.extractThumbIds("https://images.kick.com/video_thumbnails%2FDsuAwCgUc9Bh%2F3aT94dU19iXQ?v=2"),
        )
        assertEquals(
            "https://stream.kick.com/ivs/v1/196233775518/DsuAwCgUc9Bh/2026/12/3/1/27/3aT94dU19iXQ/media/hls/master.m3u8",
            KickExtractor.extractDirectSourceUrl(vod),
        )
    }

    @Test
    fun hlsParser_resolvesUrlsAndParsesMasterVariants() {
        val base = "https://stream.kick.com/ivs/v1/abc/media/hls/master.m3u8?token=1"
        assertEquals(
            "https://stream.kick.com/ivs/v1/abc/media/hls/1080p60/playlist.m3u8",
            HlsParser.resolveRelativeUrl(base, "1080p60/playlist.m3u8"),
        )
        assertEquals(
            "https://stream.kick.com/root/playlist.m3u8",
            HlsParser.resolveRelativeUrl(base, "/root/playlist.m3u8"),
        )

        val master = """
            #EXTM3U
            #EXT-X-STREAM-INF:BANDWIDTH=6000000,RESOLUTION=1920x1080,FRAME-RATE=60.000
            1080p60/playlist.m3u8
            #EXT-X-STREAM-INF:BANDWIDTH=2500000,RESOLUTION=1280x720,FRAME-RATE=30.000
            720p/playlist.m3u8
        """.trimIndent()
        val variants = HlsParser.parseMasterVariants(master)
        assertEquals(2, variants.size)
        assertEquals("1080p60", variants[0].label)
        assertEquals(1080, variants[0].height)
        assertEquals("720p", variants[1].label)
    }

    @Test
    fun timeUtils_parsesHmsAndComputesSlices() {
        assertEquals(3723.5, TimeUtils.parseHmsToSecs("01:02:03.5")!!, 1e-6)
        assertEquals(150.0, TimeUtils.parseHmsToSecs("02:30")!!, 1e-6)
        assertNull(TimeUtils.parseHmsToSecs("-5"))
        assertEquals("01:02:04", TimeUtils.formatSecsHms(3723.6))

        val (eff, sliced) = TimeUtils.computeEffectiveSliceSecs(3600.0, "00:10:00", "00:25:00")
        assertTrue(sliced)
        assertEquals(900.0, eff!!, 1e-6)
    }

    @Test
    fun updater_comparesVersionsAndParsesSha256Manifest() {
        assertTrue(GitHubUpdater.isNewerVersion("v1.2.0", "1.1.9"))
        assertTrue(GitHubUpdater.isNewerVersion("1.0.1", "1.0v"))
        assertFalse(GitHubUpdater.isNewerVersion("1.0.0", "1.0v"))
        assertFalse(GitHubUpdater.isNewerVersion("stable", "1.0.0"))

        val manifest = """
            # Checksums
            ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  5KD-android-universal.apk
            e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855 *./5KD-linux-x86_64.tar.gz
        """.trimIndent()
        assertEquals(
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            GitHubUpdater.parseSha256Manifest(manifest, "5KD-android-universal.apk"),
        )
        assertTrue(
            GitHubUpdater.isAllowedGitHubDownloadUrl(
                "https://github.com/owner/repo/releases/download/v1.1/5KD-android-universal.apk"
            )
        )
        assertFalse(GitHubUpdater.isAllowedGitHubDownloadUrl("https://evil.com/5KD.apk"))
    }
}
