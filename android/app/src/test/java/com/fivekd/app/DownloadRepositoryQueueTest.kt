package com.fivekd.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DownloadRepositoryQueueTest {

    private fun task(id: Long) = DownloadTaskItem(
        id = id,
        title = "task-$id",
        url = "",
        streamUrl = "",
        resolution = "1080p60",
        containerExt = "mp4",
        startSecs = -1.0,
        endSecs = -1.0
    )

    @Test
    fun `canceling an active download removes its queue card`() {
        val id = 900_001L
        DownloadRepository.addActive(task(id))
        assertTrue(DownloadRepository.activeDownloads.value.any { it.id == id })

        DownloadRepository.finishItem(id, DownloadStatus.CANCELED, "Canceled: test", null)

        assertNull(DownloadRepository.activeDownloads.value.firstOrNull { it.id == id })
        val archived = DownloadRepository.completedDownloads.value.firstOrNull { it.id == id }
        assertEquals(DownloadStatus.CANCELED, archived?.status)
    }
}
