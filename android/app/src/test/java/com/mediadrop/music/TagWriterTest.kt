package com.mediadrop.music

import com.mediadrop.music.data.Id3
import com.mediadrop.music.sync.TagWriter
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import kotlin.random.Random

class TagWriterTest {
    @get:Rule
    val tmp = TemporaryFolder()

    /** Noise after an MPEG header: any lost, added or changed byte shows. */
    private val sound = Random(7).nextBytes(300_000).also { byteArrayOf(-1, -5, -112, 100).copyInto(it) }
    private val cover = byteArrayOf(-1, -40, -1, -32) + Random(1).nextBytes(50_000)
    private val oldCover = byteArrayOf(-1, -40, -1, -32) + Random(2).nextBytes(20_000)
    private val fix = TagWriter.Edit("Violator", "1990-03-19", 6, "image/jpeg", cover)

    private fun file(name: String, vararg parts: ByteArray) =
        File(tmp.root, name).apply { outputStream().use { o -> parts.forEach(o::write) } }

    private fun soundOf(f: File) = f.readBytes().let { it.copyOfRange(TagWriter.readTag(f).size, it.size) }

    /** As the phone's downloader writes it. */
    private fun downloaded(): File {
        val raw = file("raw.mp3", sound)
        return File(tmp.root, "song.mp3").also { Id3.write(raw, it, "Enjoy the Silence", "Dépêche Môde", "", oldCover) }
    }

    @Test
    fun onlyTextsThatStateTheirAlphabetAreRead() {
        fun f(vararg d: Int) = listOf(TagWriter.Frame("TIT2", 0, ByteArray(d.size) { d[it].toByte() }))
        assertEquals("ï’", TagWriter.sureText(f(1, 0xFF, 0xFE, 0xEF, 0, 0x19, 0x20, 0, 0), "TIT2"))
        assertEquals("ï", TagWriter.sureText(f(3, 0xC3, 0xAF), "TIT2"))
        // Said to be Latin-1, often something else: left to Android. So are several values.
        assertNull(TagWriter.sureText(f(0, 0xEF), "TIT2"))
        assertNull(TagWriter.sureText(f(3, 0x41, 0, 0x42), "TIT2"))
        assertNull(TagWriter.sureText(f(3), "TPE1"))
    }

    @Test
    fun aFixChangesItsFieldsAndNothingElse() {
        val src = downloaded()
        val out = File(tmp.root, "out.mp3")
        TagWriter.write(src, TagWriter.edit(TagWriter.readTag(src), fix), out)
        val f = TagWriter.frames(TagWriter.readTag(out))
        assertEquals("Enjoy the Silence", TagWriter.text(f, "TIT2"))
        assertEquals("Dépêche Môde", TagWriter.text(f, "TPE1"))
        assertEquals("Violator", TagWriter.text(f, "TALB"))
        assertEquals("1990", TagWriter.text(f, "TYER"))
        assertEquals("6", TagWriter.text(f, "TRCK"))
        assertArrayEquals(cover, TagWriter.frontCover(f))
        assertEquals(1, f.count { it.id == "APIC" })
        assertArrayEquals(sound, soundOf(out))
        assertTrue(TagWriter.has(f, fix))
        assertFalse(TagWriter.has(TagWriter.frames(TagWriter.readTag(src)), fix))
        assertFalse(TagWriter.has(f, TagWriter.Edit(null, null, null, null, oldCover)))
        assertTrue(TagWriter.sameAudio(src, out))
        assertNotEquals(src.length(), out.length())
    }

    @Test
    fun theOldTagBackGivesTheSameFile() {
        val src = downloaded()
        val old = TagWriter.readTag(src)
        val fixed = File(tmp.root, "fixed.mp3")
        val back = File(tmp.root, "back.mp3")
        TagWriter.write(src, TagWriter.edit(old, fix), fixed)
        TagWriter.write(fixed, old, back)
        assertArrayEquals(src.readBytes(), back.readBytes())
        assertTrue(TagWriter.sameFile(src, back))
        assertFalse(TagWriter.sameFile(src, fixed))
    }

    @Test
    fun aFileWithoutATagGetsOne() {
        // With an ID3v1 tag at the end, which stays.
        val v1 = "TAG".toByteArray() + ByteArray(125)
        val src = file("bare.mp3", sound, v1)
        assertEquals(0, TagWriter.readTag(src).size)
        val out = File(tmp.root, "out.mp3")
        TagWriter.write(src, TagWriter.edit(ByteArray(0), fix, "Halo", "Beyoncé"), out)
        val f = TagWriter.frames(TagWriter.readTag(out))
        assertEquals("Halo", TagWriter.text(f, "TIT2"))
        assertEquals("Beyoncé", TagWriter.text(f, "TPE1"))
        assertArrayEquals(sound + v1, soundOf(out))
        // No tag before: none is made up for the names.
        assertNull(TagWriter.text(TagWriter.frames(TagWriter.edit(ByteArray(0), fix)), "TIT2"))
    }

    @Test
    fun missingValuesStayInAFixAndGoInAnUndo() {
        val src = downloaded()
        val fixed = TagWriter.edit(TagWriter.readTag(src), fix)
        val part = TagWriter.frames(TagWriter.edit(fixed, TagWriter.Edit(null, "1991", null, null, null)))
        assertEquals("Violator", TagWriter.text(part, "TALB"))
        assertEquals("1991", TagWriter.text(part, "TYER"))
        assertArrayEquals(cover, TagWriter.frontCover(part))
        val undone = TagWriter.frames(TagWriter.edit(fixed, TagWriter.Edit(null, null, null, null, null, clearMissing = true)))
        assertEquals(listOf("TIT2", "TPE1"), undone.map { it.id })
    }

    @Test
    fun version4UnsynchronisedFramesAndOtherPicturesAreKept() {
        val ufid = byteArrayOf(1, -1, 0, -32, 5)
        val back = TagWriter.Frame("APIC", 0, byteArrayOf(0) + "image/png".toByteArray() + byteArrayOf(0, 4, 0, 9, 9))
        val comment = ByteArray(300) { 'x'.code.toByte() }.also { it[0] = 3 }
        val body = TagWriter.build(4, listOf(TagWriter.Frame("TXXX", 0, comment), back, TagWriter.Frame("UFID", 0x02, ufid)))
        val f = TagWriter.frames(TagWriter.edit(body, fix))
        assertEquals("1990-03-19", TagWriter.text(f, "TDRC"))
        assertArrayEquals(comment, f.first { it.id == "TXXX" }.data)
        assertArrayEquals(byteArrayOf(1, -1, -32, 5), f.first { it.id == "UFID" }.data)
        assertEquals(0, f.first { it.id == "UFID" }.flags)
        // The new front cover comes before the back one.
        assertArrayEquals(cover, TagWriter.frontCover(f.filter { it.id == "APIC" }.take(1)))
        assertArrayEquals(back.data, f.last().data)
    }

    @Test
    fun aTagOfTheSameSizeStillChangesTheFileSize() {
        val src = downloaded()
        val a = File(tmp.root, "a.mp3")
        val b = File(tmp.root, "b.mp3")
        TagWriter.write(src, TagWriter.edit(TagWriter.readTag(src), fix), a)
        TagWriter.write(a, TagWriter.edit(TagWriter.readTag(a), TagWriter.Edit("Ultra 97", null, null, null, null)), b)
        assertNotEquals(a.length(), b.length())
        assertEquals("Ultra 97", TagWriter.text(TagWriter.frames(TagWriter.readTag(b)), "TALB"))
        assertTrue(TagWriter.sameAudio(a, b))
    }

    @Test
    fun damagedOrUnknownTagsAreRefused() {
        val good = TagWriter.readTag(downloaded())
        assertThrows(IllegalArgumentException::class.java) { TagWriter.frames(good.copyOf().also { it[3] = 2 }) }
        assertThrows(IllegalArgumentException::class.java) { TagWriter.frames(good.copyOf().also { it[14] = 0x7f }) }
        assertThrows(IllegalArgumentException::class.java) { TagWriter.readTag(file("cut.mp3", good.copyOf(100))) }
        assertFalse(TagWriter.sameAudio(file("x.mp3", good, sound), file("y.mp3", good, sound.copyOf().also { it[200_000]++ })))
    }

    /** For checks with other readers: a real MP3 (environment variable) fixed and put back. */
    @Test
    fun realFile() {
        val src = System.getenv("MEDIADROP_TEST_MP3")?.let(::File) ?: return
        val dir = File(src.parentFile, "out").apply { mkdirs() }
        val old = TagWriter.readTag(src)
        TagWriter.write(src, TagWriter.edit(old, fix, "Test tone", "MediaDrop"), File(dir, "fixed.mp3"))
        TagWriter.write(File(dir, "fixed.mp3"), old, File(dir, "back.mp3"))
        assertTrue(TagWriter.sameFile(src, File(dir, "back.mp3")))
    }
}
