package com.mediadrop.music

import com.mediadrop.music.data.artistWords
import com.mediadrop.music.data.baseTitle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class DuplicateTest {
    @Test
    fun versionsMatchTheSameSong() {
        val base = baseTitle("Alors on danse")
        assertEquals(base, baseTitle("Alors on danse (Radio Edit)"))
        assertEquals(base, baseTitle("ALORS ON DANSE [Remastered]"))
        assertEquals(baseTitle("Roxanne"), baseTitle("Roxanne - Remastered 2003"))
        assertEquals(baseTitle("Señorita"), baseTitle("Senorita"))
        assertEquals(baseTitle("Song"), baseTitle("Song feat. Someone"))
    }

    @Test
    fun differentSongsDontMatch() {
        assertNotEquals(baseTitle("Carry on Wayward Son"), baseTitle("Carry On"))
        assertNotEquals(baseTitle("One More Time"), baseTitle("One More Time - Bonus Track Interlude"))
    }

    @Test
    fun artistsAreSplit() {
        assertEquals(setOf("fyex", "hyper hamster", "pet3rpunx"), artistWords("Fyex, Hyper Hamster & PET3RPUNX"))
        assertTrue("the police" in artistWords("The Police"))
        assertTrue(artistWords("Beyoncé").contains("beyonce"))
    }
}
