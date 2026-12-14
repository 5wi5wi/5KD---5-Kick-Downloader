package com.fivekd.app

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.RandomAccessFile
import java.nio.ByteBuffer

class MatroskaMuxerTest {

    private val sps = byteArrayOf(0x67, 0x42, 0xC0.toByte(), 0x1F, 0x8C.toByte(), 0x8D.toByte(), 0x40)
    private val pps = byteArrayOf(0x68, 0xCE.toByte(), 0x3C, 0x80.toByte())

    private fun annexB(vararg nals: ByteArray): ByteArray {
        val out = ByteArrayOutputStream()
        for (nal in nals) {
            out.write(byteArrayOf(0, 0, 0, 1))
            out.write(nal)
        }
        return out.toByteArray()
    }

    @Test
    fun `annex b csd builds avcC config record`() {
        val avcC = requireNotNull(MatroskaMuxer.annexBToAvcC(annexB(sps, pps)))
        val expected = ByteArrayOutputStream().apply {
            write(1)
            write(sps[1].toInt())
            write(sps[2].toInt())
            write(sps[3].toInt())
            write(0xFF)
            write(0xE1)
            write(0)
            write(sps.size)
            write(sps)
            write(1)
            write(0)
            write(pps.size)
            write(pps)
        }.toByteArray()
        assertArrayEquals(expected, avcC)
        // lengthSizeMinusOne lives in avcC byte 4 for H.264.
        assertEquals(4, (avcC[4].toInt() and 0x03) + 1)
    }

    @Test
    fun `avcC accepts sps in csd-0 and pps in csd-1`() {
        val split = requireNotNull(MatroskaMuxer.annexBToAvcC(annexB(sps), annexB(pps)))
        assertArrayEquals(requireNotNull(MatroskaMuxer.annexBToAvcC(annexB(sps, pps))), split)
    }

    @Test
    fun `annex b access unit becomes length prefixed`() {
        val idr = byteArrayOf(0x65, 0x11, 0x22)
        val slice = byteArrayOf(0x41, 0x33)
        val input = byteArrayOf(0, 0, 1) + idr + byteArrayOf(0, 0, 1) + slice
        val expected = byteArrayOf(0, 0, 0, 3) + idr + byteArrayOf(0, 0, 0, 2) + slice
        assertArrayEquals(expected, MatroskaMuxer.annexBToLengthPrefixed(input))
    }

    @Test
    fun `hevc nal type reads six bits after forbidden bit`() {
        assertEquals(19, MatroskaMuxer.hevcNalType(0x26)) // IDR_W_RADL
        assertEquals(1, MatroskaMuxer.hevcNalType(0x02)) // TRAIL_R
        assertEquals(32, MatroskaMuxer.hevcNalType(0x40)) // VPS
        assertTrue(MatroskaMuxer.hevcNalType(0x26) in 0..21)
        assertFalse(MatroskaMuxer.hevcNalType(0x40) in 0..21)
    }

    @Test
    fun `duration is an eight byte double`() {
        val payload = MatroskaMuxer.doubleBytes(20_000_001.0)
        assertEquals(8, payload.size)
        assertEquals(20_000_001.0, ByteBuffer.wrap(payload).double, 0.0)
        // A 32-bit Float cannot represent this value; the 64-bit form can.
        assertTrue(20_000_001.0f.toDouble() != 20_000_001.0)
    }

    @Test
    fun `duration is locatable and patchable on disk`() {
        val info = byteArrayOf(0x2A, 0xD7.toByte(), 0xB1.toByte(), 0x83.toByte(), 0x00, 0x0F, 0x42, 0x40) +
            byteArrayOf(0x44, 0x89.toByte(), 0x88.toByte()) +
            MatroskaMuxer.doubleBytes(0.0)
        val offset = MatroskaMuxer.indexOfDuration(info)
        assertEquals(11, offset)

        val file = File.createTempFile("mkvdur", ".bin")
        try {
            file.writeBytes(info)
            RandomAccessFile(file, "rw").use { raf ->
                raf.seek(offset.toLong())
                raf.write(MatroskaMuxer.doubleBytes(20_000_001.0))
            }
            assertEquals(20_000_001.0, ByteBuffer.wrap(file.readBytes(), offset, 8).double, 0.0)
        } finally {
            file.delete()
        }
    }
}
