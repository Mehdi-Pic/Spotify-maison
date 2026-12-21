package com.mediadrop.music.sync

import com.mediadrop.music.data.UserPlaylist
import kotlin.math.abs

/**
 * "The newest change wins" (last writer wins), for likes, hidden songs and playlists: what makes
 * an un-like or a deleted playlist carry over in a sync. Plain Kotlin, no Android: unit-tested on
 * the JVM (StateMergeTest) with the same cases as the PC's `pc/core/src/lww.rs`
 * (`pc/core/src/lww_vectors.txt`).
 *
 * Every like and every playlist keeps the time it last changed, and every removal is remembered
 * with its time. Time 0 means "not known" (saved by an app from before the times): older than
 * anything, but never removed unless the other side really holds a removal.
 */
object StateMerge {
    /** Liked (or hidden) songs, most recent first, with when; and the ones removed, with when. */
    data class Marks(val on: Map<String, Long> = emptyMap(), val off: Map<String, Long> = emptyMap())

    /** The app's playlists (each with its modified time) and the deleted ones. */
    data class Lists(val on: List<UserPlaylist> = emptyList(), val off: Map<String, Long> = emptyMap())

    private fun mergeOff(a: Map<String, Long>, b: Map<String, Long>): Map<String, Long> {
        val off = LinkedHashMap(a)
        for ((k, t) in b) off[k] = maxOf(t, off[k] ?: t)
        return off
    }

    /** A change made at [now] to something last changed at [last]: always after it, even when the clock was set back. */
    private fun after(now: Long, last: Long?): Long = if (last == null) now else maxOf(now, last + 1)

    /** Both sides' marks together (a sync). */
    fun mergeMarks(here: Marks, there: Marks): Marks {
        val all = LinkedHashMap(here.on)
        for ((k, t) in there.on) all[k] = maxOf(t, all[k] ?: t)
        val off = mergeOff(here.off, there.off)
        val on = all.entries.filter { (k, t) -> t >= (off[k] ?: t) }.sortedByDescending { it.value }.associate { it.key to it.value }
        return Marks(on, off - on.keys)
    }

    /** The user's edit: [list] is what the marks are now. Dates what was added and removed. */
    fun changeMarks(old: Marks, list: Collection<String>, now: Long): Marks {
        val on = list.distinct().associateWith { old.on[it] ?: after(now, old.off[it]) }
        val gone = old.on.filterKeys { it !in on }.mapValues { after(now, it.value) }
        return Marks(on, old.off - on.keys + gone)
    }

    /**
     * A backup file restored by the user: only adds. What was removed here comes back as a new
     * change, so the next sync does not remove it again.
     */
    fun restoreMarks(here: Marks, file: Marks, now: Long): Marks {
        val fresh = file.on.filterKeys { it !in here.on }.mapValues { (k, t) -> here.off[k]?.let { after(now, it) } ?: t }
        return Marks(here.on + fresh, here.off - fresh.keys)
    }

    /** Both sides' playlists together (a sync): of each one, the version changed last, whole. */
    fun mergeLists(here: Lists, there: Lists): Lists {
        val all = here.on.associateByTo(LinkedHashMap()) { it.id }
        for (q in there.on) {
            val p = all[q.id]
            if (p == null || q.modified >= p.modified) all[q.id] = q
        }
        val off = mergeOff(here.off, there.off)
        val on = all.values.filter { it.modified >= (off[it.id] ?: 0L) }
        return Lists(on, off - on.mapTo(HashSet()) { it.id })
    }

    /** The user's edit: [list] is what the playlists are now. Dates the changed and the deleted ones. */
    fun changeLists(old: Lists, list: List<UserPlaylist>, now: Long): Lists {
        val had = old.on.associateBy { it.id }
        val on = list.map { p ->
            val was = had[p.id]
            p.copy(modified = if (was != null && was.name == p.name && was.keys == p.keys) was.modified else after(now, was?.modified ?: old.off[p.id]))
        }
        val ids = on.mapTo(HashSet()) { it.id }
        return Lists(on, old.off - ids + old.on.filter { it.id !in ids }.associate { it.id to after(now, it.modified) })
    }

    /** A backup file restored by the user: its playlists come back as they are in it, the others stay. */
    fun restoreLists(here: Lists, file: Lists, now: Long): Lists {
        val all = here.on.associateByTo(LinkedHashMap()) { it.id }
        for (q in file.on) {
            val p = all[q.id]
            if (p != null && p.name == q.name && p.keys == q.keys) continue
            val last = p?.modified ?: here.off[q.id]
            all[q.id] = if (last == null) q else q.copy(modified = after(now, last))
        }
        return Lists(all.values.toList(), here.off - all.keys)
    }

    private fun moved(t: Long, by: Long) = if (t > 0) maxOf(1L, t + by) else t

    /** The other device's times brought to this device's clock. */
    fun shift(m: Marks, by: Long) = Marks(m.on.mapValues { moved(it.value, by) }, m.off.mapValues { moved(it.value, by) })

    fun shift(l: Lists, by: Long) = Lists(l.on.map { it.copy(modified = moved(it.modified, by)) }, l.off.mapValues { moved(it.value, by) })

    /**
     * How far to move the times of a state exported at [created] (the other device's clock) and
     * received at [now]: 0 while the clocks agree within a minute.
     */
    fun clockShift(created: Long, now: Long): Long = if (created > 0 && abs(now - created) > 60_000) now - created else 0
}
