package com.mediadrop.music

import com.mediadrop.music.data.UserPlaylist
import com.mediadrop.music.sync.StateMerge
import com.mediadrop.music.sync.StateMerge.Lists
import com.mediadrop.music.sync.StateMerge.Marks
import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.File

/** The cases of `pc/core/src/lww_vectors.txt`, also run by the PC: both sides decide alike. */
class StateMergeTest {
    private fun words(s: String) = s.split(' ').filter { it.isNotBlank() }

    private fun times(s: String, sep: Char) = words(s).associate { it.substringBefore(sep) to it.substringAfter(sep).toLong() }

    private fun marks(s: String) = Marks(times(s.substringBefore('|'), '='), times(s.substringAfter('|', ""), '='))

    private fun lists(s: String) = Lists(
        words(s.substringBefore('|')).map { w ->
            val (id, at, name, keys) = w.split(':', '@')
            UserPlaylist(id, name, keys.split(',').filter { it.isNotEmpty() }, created = 0, modified = at.toLong())
        },
        times(s.substringAfter('|', ""), '@'),
    )

    /** Equal, the order of the songs included. */
    private fun same(name: String, want: Marks, got: Marks) {
        assertEquals(name, want, got)
        assertEquals(name, want.on.keys.toList(), got.on.keys.toList())
    }

    @Test
    fun sharedCases() {
        // Unit tests run in the module's folder (android/app).
        val blocks = File("../../pc/core/src/lww_vectors.txt").readText().replace("\r", "").split("\ncase: ").drop(1)
        for (block in blocks) {
            val lines = block.lines()
            val name = lines.first()
            fun field(f: String) = lines.firstOrNull { it.startsWith(f) }?.removePrefix(f)?.trim().orEmpty()
            val op = field("op:")
            val now = field("now:").toLongOrNull() ?: 0
            if (field("kind:") == "marks") {
                val h = marks(field("here:"))
                val t = marks(field("there:"))
                val got = when (op) {
                    "merge" -> StateMerge.mergeMarks(h, t)
                    "change" -> StateMerge.changeMarks(h, t.on.keys, now)
                    "restore" -> StateMerge.restoreMarks(h, t, now)
                    "shift" -> StateMerge.shift(h, now)
                    else -> error("$name: op $op")
                }
                same(name, marks(field("want:")), got)
                if (op == "merge") same(name, got, StateMerge.mergeMarks(got, t))
            } else {
                val h = lists(field("here:"))
                val t = lists(field("there:"))
                val got = when (op) {
                    "merge" -> StateMerge.mergeLists(h, t)
                    "change" -> StateMerge.changeLists(h, t.on, now)
                    "restore" -> StateMerge.restoreLists(h, t, now)
                    else -> error("$name: op $op")
                }
                assertEquals(name, lists(field("want:")), got)
            }
        }
        assertEquals(21, blocks.size)
    }

    @Test
    fun clocksThatDifferAreBroughtTogether() {
        assertEquals(0, StateMerge.clockShift(1_000_000, 1_030_000))
        assertEquals(0, StateMerge.clockShift(0, 5_000_000))
        assertEquals(-3_600_000, StateMerge.clockShift(10_000_000, 6_400_000))
    }
}
