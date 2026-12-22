package com.mediadrop.music.data

import java.text.Normalizer

/** Lower case, no accents, punctuation as single spaces: "Beyoncé - Halo!" -> "beyonce halo". */
fun normalize(s: String): String =
    Normalizer.normalize(s.lowercase(), Normalizer.Form.NFD)
        .replace(Regex("""\p{M}+"""), "")
        .replace(Regex("""[^\p{L}\p{N}]+"""), " ").trim()

/** Title without "(Radio Edit)", "[Remastered]", "feat. X" or "- 2011 Remaster". */
fun baseTitle(title: String): String = normalize(bareTitle(title))

/** The same, as written: "Can't Stop (Radio Edit)" -> "Can't Stop". */
fun bareTitle(title: String): String =
    title.replace(Regex("""[(\[].*?[)\]]"""), " ")
        .replace(Regex("""(?i)\s(feat|ft|featuring)\.?\s.*$"""), " ")
        .replace(Regex("""(?i)\s-\s.*(remaster|version|edit|mix|live).*$"""), " ").trim()

/** "Fyex, Hyper Hamster & PET3RPUNX" -> each artist, normalized. */
fun artistWords(artist: String): Set<String> =
    splitArtists(artist).map(::normalize).filter { it.isNotEmpty() }.toSet()

/** "Fyex, Hyper Hamster & PET3RPUNX" -> each artist as written ("AC/DC" stays whole). */
fun splitArtists(artist: String): List<String> =
    artist.split(Regex("""(?i),|&| x | feat\.? | ft\.? |;"""))
        .map { it.trim() }.filter { it.isNotEmpty() }

/** See [Track.key]. The length is rounded to the second. */
fun trackKey(artist: String, title: String, durationMs: Long): String =
    normalize(artist) + "|" + normalize(title) + "|" + ((durationMs + 500) / 1000)

/** Same song (any version) by the same artist, as the download popup warns about. */
fun sameSong(title: String, artist: String, t: Track): Boolean {
    val base = baseTitle(title)
    if (base.isEmpty() || baseTitle(t.title) != base) return false
    val want = artistWords(artist)
    val have = artistWords(t.artist)
    return want.isEmpty() || have.isEmpty() || have.any { it in want }
}
