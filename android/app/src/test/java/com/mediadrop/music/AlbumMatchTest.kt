package com.mediadrop.music

import com.mediadrop.music.data.AlbumMatch
import com.mediadrop.music.data.AlbumMatch.Song
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import kotlin.math.abs

/** The PC's own cases (`pc/core/src/fixmeta/cases.json`): both apps must find the same records. */
class AlbumMatchTest {
    /** Just enough JSON for the cases file (Android's org.json is not there in JVM tests). */
    private class Json(private val s: String) {
        private var i = 0
        fun read(): Any? = value().also { ws(); require(i == s.length) }
        private fun ws() { while (i < s.length && s[i].isWhitespace()) i++ }
        private fun value(): Any? {
            ws()
            return when (s[i]) {
                '{' -> LinkedHashMap<String, Any?>().also { m -> items('}') { val k = string(); ws(); require(s[i++] == ':'); m[k] = value() } }
                '[' -> ArrayList<Any?>().also { l -> items(']') { l.add(value()) } }
                '"' -> string()
                't' -> true.also { i += 4 }
                'f' -> false.also { i += 5 }
                'n' -> null.also { i += 4 }
                else -> { val from = i; while (i < s.length && s[i] in "-0123456789") i++; s.substring(from, i).toLong() }
            }
        }
        private fun items(end: Char, one: () -> Unit) {
            i++
            while (true) {
                ws()
                if (s[i] == end) { i++; return }
                if (s[i] == ',') { i++; ws() }
                one()
            }
        }
        private fun string(): String {
            require(s[i++] == '"')
            val out = StringBuilder()
            while (s[i] != '"') {
                if (s[i] != '\\') { out.append(s[i++]); continue }
                when (val c = s[i + 1]) {
                    'u' -> { out.append(s.substring(i + 2, i + 6).toInt(16).toChar()); i += 4 }
                    'n' -> out.append('\n')
                    't' -> out.append('\t')
                    else -> out.append(c)
                }
                i += 2
            }
            i++
            return out.toString()
        }
    }

    private val cases by lazy {
        val f = generateSequence(File("").absoluteFile) { it.parentFile }.map { File(it, "pc/core/src/fixmeta/cases.json") }.first { it.exists() }
        @Suppress("UNCHECKED_CAST")
        (Json(f.readText()).read() as List<Map<String, Any?>>)
    }

    private fun song(c: Map<String, Any?>) = Song(c["title"] as String, c["artist"] as String, c["duration_ms"] as Long)

    /** The search by length: only what is this long. */
    private fun near(c: Map<String, Any?>) = mapOf("recordings" to (c["recordings"] as List<*>).filter { r ->
        ((r as Map<*, *>)["length"] as? Long)?.let { abs(it - c["duration_ms"] as Long) <= AlbumMatch.MAX_LENGTH_GAP_MS } == true
    })

    @Test
    fun `the PC's cases give the same records`() {
        assertTrue(cases.size > 35)
        for (c in cases) {
            val got = AlbumMatch.choose(song(c), near(c), if (c["alone"] == true) null else c)
            val want = c["want"] as Map<*, *>?
            val name = "${c["title"]} by ${c["artist"]}: $got"
            if (want == null) {
                assertNull(name, got)
                continue
            }
            assertTrue(name, got != null && (want["album"] as String) in got.album)
            assertEquals(name, listOf(want["year"], want["track"], want["doubt"]), listOf(got!!.year?.toLong(), got.track?.toLong(), got.doubt))
        }
    }

    @Test
    fun `the questions are the PC's`() {
        assertEquals(
            "(recording:\"Roxanne\" AND artist:\"The Police\" AND dur:[189000 TO 195000])",
            AlbumMatch.clause(Song("Roxanne (Official Video)", "The Police, Sting", 192_000)),
        )
        assertTrue("\"Can't Stop\"" in AlbumMatch.clause(Song("Can't Stop (Radio Edit)", "Red Hot Chili Peppers", 269_000))!!)
        assertNull(AlbumMatch.clause(Song("Roxanne", "Unknown artist", 192_000)))
        assertNull(AlbumMatch.clause(Song("Roxanne", "", 192_000)))
    }

    @Test
    fun `another album name is never replaced`() {
        val f = AlbumMatch.Found("Violator", 1990, 6, "r", "g", null)
        assertTrue(AlbumMatch.sure("", f))
        assertTrue(AlbumMatch.sure("VIOLATOR", f))
        assertFalse(AlbumMatch.sure("The Best Of", f))
        assertFalse(AlbumMatch.sure("", f.copy(doubt = "a soundtrack")))
    }
}
