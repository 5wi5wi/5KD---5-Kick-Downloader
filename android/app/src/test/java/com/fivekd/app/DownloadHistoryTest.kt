package com.fivekd.app

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Test

class DownloadHistoryTest {

    private fun item(id: Long, status: DownloadStatus = DownloadStatus.COMPLETED) =
        DownloadTaskItem(
            id = id,
            title = "VOD $id",
            url = "https://kick.com/video/$id",
            streamUrl = "https://cdn.kick.com/$id/master.m3u8",
            resolution = "1080p60",
            containerExt = "MP4",
            startSecs = 12.5,
            endSecs = 90.0,
            progress = 1f,
            statusText = "Saved",
            status = status,
            savedLocation = "/sdcard/5KD/vod-$id.mp4",
            savedUri = "content://media/$id",
            savedMimeType = "video/mp4"
        )

    @Test
    fun `history round trips through json`() {
        val items = listOf(item(3), item(7, DownloadStatus.FAILED))

        val restored = DownloadRepository.parseHistory(
            DownloadRepository.historyToJson(items, nextId = 8)
        )

        assertEquals(2, restored.completed.size)
        assertEquals(8L, restored.nextId)
        assertEquals(items[0], restored.completed[0])
        assertEquals(items[1], restored.completed[1])
    }

    @Test
    fun `next id follows the highest restored id`() {
        val restored = DownloadRepository.parseHistory(
            DownloadRepository.historyToJson(listOf(item(41)), nextId = 1)
        )

        assertEquals(42L, restored.nextId)
    }

    @Test
    fun `empty history yields a fresh id counter`() {
        val restored = DownloadRepository.parseHistory(JSONObject())

        assertEquals(0, restored.completed.size)
        assertEquals(1L, restored.nextId)
    }

    @Test
    fun `unknown status falls back to completed`() {
        val json = DownloadRepository.historyToJson(listOf(item(5)), nextId = 6)
        json.getJSONArray("completed").getJSONObject(0).put("status", "BOGUS")

        val restored = DownloadRepository.parseHistory(json)

        assertEquals(DownloadStatus.COMPLETED, restored.completed[0].status)
    }
}
