package com.mediadrop.music

import com.mediadrop.music.data.Lyrics
import com.mediadrop.music.data.LyricsRepository
import com.mediadrop.music.data.Track
import com.mediadrop.music.download.LinkResolver
import com.mediadrop.music.ui.SortMode
import com.mediadrop.music.ui.sortTracks
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class FeaturesTest {
    @Test
    fun lrcLinesAreParsedAndSorted() {
        val lines = LyricsRepository.parseLrc(
            """
            [ar:Someone]
            [00:12.50]Second
            [00:05.00][01:00.00]First and again
            [00:20.00]
            """.trimIndent()
        )
        assertEquals(listOf(5_000L, 12_500L, 20_000L, 60_000L), lines.map { it.timeMs })
        assertEquals("First and again", lines[0].text)
        assertEquals("", lines[2].text)
    }

    @Test
    fun spotifyLinksAreRecognized() {
        assertEquals("track" to "4uLU6hMCjMI75M1A2tKUQC",
            LinkResolver.spotifyRef("https://open.spotify.com/intl-fr/track/4uLU6hMCjMI75M1A2tKUQC?si=abc"))
        assertEquals("playlist" to "37i9dQZF1DXcBWIGoYBM5M",
            LinkResolver.spotifyRef("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M"))
        assertEquals("album" to "1DFixLWuPkv3KT3TnV35m3", LinkResolver.spotifyRef("spotify:album:1DFixLWuPkv3KT3TnV35m3"))
        assertNull(LinkResolver.spotifyRef("https://example.com/track/1"))
    }

    @Test
    fun youtubeLinksAreRecognized() {
        assertEquals("dQw4w9WgXcQ", LinkResolver.youtubeVideoId("https://youtu.be/dQw4w9WgXcQ?t=3"))
        assertEquals("dQw4w9WgXcQ", LinkResolver.youtubeVideoId("https://www.youtube.com/watch?app=desktop&v=dQw4w9WgXcQ"))
        assertEquals("dQw4w9WgXcQ", LinkResolver.youtubeVideoId("https://music.youtube.com/watch?v=dQw4w9WgXcQ&list=RD"))
        assertEquals("dQw4w9WgXcQ", LinkResolver.youtubeVideoId("https://youtube.com/shorts/dQw4w9WgXcQ"))
    }

    @Test
    fun sharedTextGivesTheLink() {
        assertEquals(
            "https://open.spotify.com/track/abc",
            LinkResolver.findUrl("Listen to this on Spotify: https://open.spotify.com/track/abc."),
        )
        assertNull(LinkResolver.findUrl("daft punk one more time"))
    }

    @Test
    fun videoTitlesAreSplit() {
        assertEquals("Daft Punk" to "One More Time",
            LinkResolver.splitTitle("Daft Punk - One More Time (Official Video)", "Daft Punk"))
        assertEquals("Stromae" to "Alors on danse",
            LinkResolver.splitTitle("Alors on danse [Clip Officiel]", "StromaeVEVO"))
        assertEquals("Angèle" to "Balance ton quoi", LinkResolver.splitTitle("Balance ton quoi", "Angèle - Topic"))
    }

    @Test
    fun sorting() {
        fun t(title: String, artist: String, album: String, modified: Long) =
            Track("/m/$title.mp3", title, artist, album, 1000, null, 1, modified)
        val list = listOf(t("b", "Zed", "", 3), t("a", "Abba", "Gold", 1), t("c", "Abba", "Arrival", 2))
        assertEquals(listOf("a", "b", "c"), sortTracks(list, SortMode.Title).map { it.title })
        assertEquals(listOf("c", "a", "b"), sortTracks(list, SortMode.Artist).map { it.title })
        assertEquals(listOf("c", "a", "b"), sortTracks(list, SortMode.Album).map { it.title })
        assertEquals(listOf("b", "c", "a"), sortTracks(list, SortMode.Added).map { it.title })
        assertEquals(list, sortTracks(list, SortMode.Custom))
    }
}
