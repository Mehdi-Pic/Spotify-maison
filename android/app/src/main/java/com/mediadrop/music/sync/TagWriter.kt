package com.mediadrop.music.sync

import java.io.File
import java.io.InputStream
import java.io.RandomAccessFile

/**
 * Changes the album, year, track number and front cover of an MP3's ID3v2 tag. Every other frame
 * is kept as it is, and what follows the tag (the audio) is copied byte for byte. No Android
 * class here: checked by JVM tests.
 */
object TagWriter {
    /** Null leaves a field as it is, unless [clearMissing] (an undo): then it is removed. */
    class Edit(
        val album: String?,
        val date: String?,
        val track: Int?,
        val coverMime: String?,
        val cover: ByteArray?,
        val clearMissing: Boolean = false,
    )

    class Frame(val id: String, val flags: Int, val data: ByteArray)

    /** The ID3v2 tag at the start of [file], as it is; empty when there is none. */
    fun readTag(file: File): ByteArray = RandomAccessFile(file, "r").use { f ->
        val head = ByteArray(10)
        if (f.length() < 10) return ByteArray(0)
        f.readFully(head)
        val len = tagLength(head)
        require(len <= f.length()) { "damaged ID3 tag" }
        ByteArray(len).also { f.seek(0); f.readFully(it) }
    }

    private fun tagLength(h: ByteArray): Int {
        if (h[0] != 'I'.code.toByte() || h[1] != 'D'.code.toByte() || h[2] != '3'.code.toByte()) return 0
        val footer = if (h[3].toInt() == 4 && h[5].toInt() and 0x10 != 0) 10 else 0
        return 10 + syncsafe(h, 6) + footer
    }

    private fun syncsafe(b: ByteArray, at: Int) =
        (b[at].toInt() and 0x7f shl 21) or (b[at + 1].toInt() and 0x7f shl 14) or (b[at + 2].toInt() and 0x7f shl 7) or (b[at + 3].toInt() and 0x7f)

    private fun int32(b: ByteArray, at: Int) =
        (b[at].toInt() and 0xff shl 24) or (b[at + 1].toInt() and 0xff shl 16) or (b[at + 2].toInt() and 0xff shl 8) or (b[at + 3].toInt() and 0xff)

    /** Undoes "unsynchronisation": a zero byte was added after each 0xFF. */
    private fun resync(b: ByteArray): ByteArray {
        val out = java.io.ByteArrayOutputStream(b.size)
        var i = 0
        while (i < b.size) {
            out.write(b[i].toInt())
            if (b[i] == 0xFF.toByte() && i + 1 < b.size && b[i + 1] == 0.toByte()) i++
            i++
        }
        return out.toByteArray()
    }

    fun frames(tag: ByteArray): List<Frame> {
        if (tag.isEmpty()) return emptyList()
        val version = tag[3].toInt()
        require(version == 3 || version == 4) { "ID3v2.$version tags are not supported" }
        val flags = tag[5].toInt()
        var body = tag.copyOfRange(10, 10 + syncsafe(tag, 6))
        if (version == 3 && flags and 0x80 != 0) body = resync(body)
        var at = 0
        if (flags and 0x40 != 0) at = if (version == 3) 4 + int32(body, 0) else syncsafe(body, 0)
        val out = ArrayList<Frame>()
        // Zeros after the last frame are padding.
        while (at + 10 <= body.size && body[at] != 0.toByte()) {
            val id = String(body, at, 4, Charsets.ISO_8859_1)
            require(id.all { it in 'A'..'Z' || it in '0'..'9' }) { "damaged ID3 tag" }
            val size = if (version == 3) int32(body, at + 4) else syncsafe(body, at + 4)
            var f = (body[at + 8].toInt() and 0xff shl 8) or (body[at + 9].toInt() and 0xff)
            require(size >= 0 && size <= body.size - at - 10) { "damaged ID3 tag" }
            var data = body.copyOfRange(at + 10, at + 10 + size)
            if (version == 4 && f and 0x02 != 0) {
                data = resync(data)
                f = f and 0x02.inv()
            }
            out.add(Frame(id, f, data))
            at += 10 + size
        }
        return out
    }

    /** The text of a T*** frame, or null. */
    fun text(frames: List<Frame>, id: String): String? {
        val d = frames.firstOrNull { it.id == id }?.data ?: return null
        if (d.isEmpty()) return null
        val charset = when (d[0].toInt()) { 0 -> Charsets.ISO_8859_1; 1 -> Charsets.UTF_16; 2 -> Charsets.UTF_16BE; else -> Charsets.UTF_8 }
        return String(d, 1, d.size - 1, charset).trimEnd('\u0000').ifEmpty { null }
    }

    /** [text] when the frame states its alphabet (Unicode) and holds one value, else null. */
    fun sureText(frames: List<Frame>, id: String): String? {
        val d = frames.firstOrNull { it.id == id }?.data ?: return null
        return if (d.isEmpty() || d[0].toInt() !in 1..3) null else text(frames, id)?.takeIf { '\u0000' !in it }
    }

    /** The front cover's bytes (picture type 3), or null. */
    fun frontCover(frames: List<Frame>): ByteArray? = frames.firstNotNullOfOrNull { f ->
        if (f.id != "APIC") return@firstNotNullOfOrNull null
        val type = pictureType(f)
        if (type.second != FRONT) null else {
            // Encoding, MIME, 0, type, description, 0 (two zeros in UTF-16), picture.
            var i = type.first + 1
            val wide = f.data[0].toInt() in 1..2
            if (wide) { while (i + 1 < f.data.size && (f.data[i].toInt() != 0 || f.data[i + 1].toInt() != 0)) i += 2; i += 2 }
            else { while (i < f.data.size && f.data[i].toInt() != 0) i++; i++ }
            if (i >= f.data.size) null else f.data.copyOfRange(i, f.data.size)
        }
    }

    /** Position and value of the picture type byte. */
    private fun pictureType(f: Frame): Pair<Int, Int> {
        var i = 1
        while (i < f.data.size && f.data[i].toInt() != 0) i++
        return (i + 1) to (f.data.getOrNull(i + 1)?.toInt() ?: -1)
    }

    /** True when the tag [frames] already says everything [edit] says. */
    fun has(frames: List<Frame>, edit: Edit): Boolean {
        fun same(value: String?, now: String?) = if (value == null) !edit.clearMissing || now == null else value == now
        val year = text(frames, "TYER")
        val date = if (year != null) same(edit.date?.take(4), year) else same(edit.date, text(frames, "TDRC"))
        val cover = frontCover(frames)
        return same(edit.album, text(frames, "TALB")) && date &&
            same(edit.track?.toString(), text(frames, "TRCK")?.substringBefore('/')) &&
            if (edit.cover == null) !edit.clearMissing || cover == null else cover != null && cover.contentEquals(edit.cover)
    }

    /**
     * The tag [old] with [edit] in it. [title] and [artist] are for a file without an ID3v2 tag
     * (null: not known from any tag): the new tag hides an older ID3v1 one, so it repeats them.
     */
    fun edit(old: ByteArray, edit: Edit, title: String? = null, artist: String? = null): ByteArray {
        val version = if (old.isEmpty()) 3 else old[3].toInt()
        val kept = frames(old).toMutableList()
        val new = ArrayList<Frame>()
        fun set(value: String?, id: String, vararg drop: String) {
            if (value == null && !edit.clearMissing) return
            kept.removeAll { it.id == id || it.id in drop }
            if (value != null) new.add(Frame(id, 0, textData(value)))
        }
        if (old.isEmpty()) {
            title?.let { new.add(Frame("TIT2", 0, textData(it))) }
            artist?.let { new.add(Frame("TPE1", 0, textData(it))) }
        }
        set(edit.album, "TALB")
        if (version == 3) set(edit.date?.take(4), "TYER", "TDAT", "TIME", "TDRC") else set(edit.date, "TDRC", "TYER", "TDAT")
        set(edit.track?.toString(), "TRCK")
        if (edit.cover != null || edit.clearMissing) kept.removeAll { it.id == "APIC" && pictureType(it).second == FRONT }
        if (edit.cover != null) {
            val mime = (edit.coverMime ?: "image/jpeg").toByteArray(Charsets.ISO_8859_1)
            new.add(Frame("APIC", 0, byteArrayOf(0) + mime + byteArrayOf(0, FRONT.toByte(), 0) + edit.cover))
        }
        // Other pictures last: players take the first one.
        val (pictures, others) = kept.partition { it.id == "APIC" }
        return build(version, others + new + pictures)
    }

    private fun textData(s: String) = byteArrayOf(1, 0xFF.toByte(), 0xFE.toByte()) + s.toByteArray(Charsets.UTF_16LE)

    /** A tag with [frames], and [padding] zeros. */
    fun build(version: Int, frames: List<Frame>, padding: Int = 0): ByteArray {
        val out = java.io.ByteArrayOutputStream()
        fun size(n: Int, safe: Boolean) {
            val bits = if (safe) 7 else 8
            for (i in 3 downTo 0) out.write(n ushr (bits * i) and (1 shl bits) - 1)
        }
        val total = frames.sumOf { 10 + it.data.size } + padding
        require(total < 1 shl 28) { "tag too large" }
        out.write(byteArrayOf('I'.code.toByte(), 'D'.code.toByte(), '3'.code.toByte(), version.toByte(), 0, 0))
        size(total, safe = true)
        for (f in frames) {
            out.write(f.id.toByteArray(Charsets.ISO_8859_1))
            size(f.data.size, safe = version == 4)
            out.write(f.flags ushr 8 and 0xff)
            out.write(f.flags and 0xff)
            out.write(f.data)
        }
        out.write(ByteArray(padding))
        return out.toByteArray()
    }

    /**
     * Writes [dst]: [tag], then [src] without its own tag. The two files never have the same
     * size (a few zeros are added if they would): the library notices a change by the size,
     * since the date stays.
     */
    fun write(src: File, tag: ByteArray, dst: File) {
        val old = readTag(src)
        val full = if (tag.isNotEmpty() && tag.size == old.size && !tag.contentEquals(old))
            build(tag[3].toInt(), frames(tag), tag.size - 10 - frames(tag).sumOf { 10 + it.data.size } + 16) else tag
        dst.outputStream().buffered().use { out ->
            out.write(full)
            src.inputStream().use { it.skipFully(old.size.toLong()); it.copyTo(out) }
        }
    }

    /** True when both files hold the same bytes after their tags. */
    fun sameAudio(a: File, b: File): Boolean {
        val (ta, tb) = readTag(a).size.toLong() to readTag(b).size.toLong()
        if (a.length() - ta != b.length() - tb) return false
        return a.inputStream().buffered(CHUNK).use { x ->
            b.inputStream().buffered(CHUNK).use { y ->
                x.skipFully(ta)
                y.skipFully(tb)
                sameRest(x, y)
            }
        }
    }

    fun sameFile(a: File, b: File): Boolean = a.length() == b.length() &&
        a.inputStream().buffered(CHUNK).use { x -> b.inputStream().buffered(CHUNK).use { y -> sameRest(x, y) } }

    private fun sameRest(x: InputStream, y: InputStream): Boolean {
        while (true) {
            val c = x.read()
            if (c != y.read()) return false
            if (c < 0) return true
        }
    }

    private fun InputStream.skipFully(n: Long) {
        var left = n
        while (left > 0) {
            val s = skip(left)
            require(s > 0) { "file cut short" }
            left -= s
        }
    }

    private const val FRONT = 3
    private const val CHUNK = 256 * 1024
}
