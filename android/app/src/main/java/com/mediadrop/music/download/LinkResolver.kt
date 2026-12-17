package com.mediadrop.music.download

import com.mediadrop.music.data.DownloadItem
import com.mediadrop.music.data.Downloader
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder

/** What a link holds: one song, or a list (album, playlist). */
sealed interface LinkContent {
    data class Single(val item: DownloadItem) : LinkContent
    data class Collection(
        val name: String,
        val coverUrl: String,
        val items: List<DownloadItem>,
        /** Spotify gives at most 100 songs of a playlist: the real count, when larger. */
        val total: Int = items.size,
    ) : LinkContent
}

/**
 * Turns a shared or pasted link into songs: Spotify (track, album, playlist) through its public
 * embed page, YouTube videos through oEmbed, anything else yt-dlp knows (YouTube playlists,
 * SoundCloud…) through yt-dlp itself.
 */
class LinkResolver(private val downloader: Downloader) {

    suspend fun resolve(url: String): LinkContent {
        spotifyRef(url)?.let { (kind, id) -> return spotify(kind, id) }
        youtubeVideoId(url)?.let { id -> if (!isYoutubePlaylistPage(url)) return youtube(id) }
        return generic(url)
    }

    // ---- Spotify -------------------------------------------------------------------------------

    private suspend fun spotify(kind: String, id: String): LinkContent = withContext(Dispatchers.IO) {
        val html = get("https://open.spotify.com/embed/$kind/$id")
        val json = Regex("""<script id="__NEXT_DATA__"[^>]*>(.*?)</script>""", RegexOption.DOT_MATCHES_ALL)
            .find(html)?.groupValues?.get(1) ?: throw IllegalStateException("Spotify link unreadable")
        val entity = JSONObject(json).getJSONObject("props").getJSONObject("pageProps")
            .getJSONObject("state").getJSONObject("data").getJSONObject("entity")
        val name = entity.optString("title").ifEmpty { entity.optString("name", "Spotify") }
        val cover = spotifyCover(entity)
        if (kind == "track") {
            val artists = entity.optJSONArray("artists")
            val artist = if (artists == null) "" else List(artists.length()) { artists.getJSONObject(it).optString("name") }.joinToString(", ")
            return@withContext LinkContent.Single(
                DownloadItem(null, name, artist, "", cover, entity.optLong("duration"))
            )
        }
        val list = entity.optJSONArray("trackList")
        val items = if (list == null) emptyList() else List(list.length()) { i ->
            val t = list.getJSONObject(i)
            DownloadItem(
                source = null,
                title = t.optString("title"),
                artist = t.optString("subtitle").replace(' ', ' '),
                album = if (kind == "album") name else "",
                // A playlist's cover is not the song's: the YouTube Music match gives the right one.
                coverUrl = if (kind == "album") cover else "",
                durationMs = t.optLong("duration"),
            )
        }.filter { it.title.isNotBlank() }
        LinkContent.Collection(name, cover, items)
    }

    private fun spotifyCover(entity: JSONObject): String {
        val sources = entity.optJSONObject("coverArt")?.optJSONArray("sources")
            ?: entity.optJSONObject("visualIdentity")?.optJSONArray("image") ?: return ""
        var best = ""
        var width = -1
        for (i in 0 until sources.length()) {
            val s = sources.getJSONObject(i)
            val w = s.optInt("maxWidth", s.optInt("width", 0))
            if (s.optString("url").isNotEmpty() && w > width) { best = s.getString("url"); width = w }
        }
        return best
    }

    // ---- YouTube -------------------------------------------------------------------------------

    private suspend fun youtube(id: String): LinkContent = withContext(Dispatchers.IO) {
        val watch = "https://www.youtube.com/watch?v=$id"
        val o = JSONObject(get("https://www.youtube.com/oembed?format=json&url=" + URLEncoder.encode(watch, "UTF-8")))
        val (artist, title) = splitTitle(o.optString("title"), o.optString("author_name"))
        LinkContent.Single(
            DownloadItem(watch, title, artist, "", "https://i.ytimg.com/vi/$id/maxresdefault.jpg", 0)
        )
    }

    // ---- Anything else: yt-dlp ---------------------------------------------------------------

    private suspend fun generic(url: String): LinkContent {
        val o = downloader.probe(url)
        if (o.optString("_type") == "playlist" || o.has("entries")) {
            val entries = o.optJSONArray("entries")
            val items = if (entries == null) emptyList() else (0 until entries.length()).mapNotNull { i ->
                val e = entries.optJSONObject(i) ?: return@mapNotNull null
                entryItem(e)
            }
            if (items.isEmpty()) throw IllegalStateException("No songs found at this link")
            val cover = o.optJSONArray("thumbnails")?.let { t -> if (t.length() > 0) t.getJSONObject(t.length() - 1).optString("url") else "" }
                ?: items.first().coverUrl
            return LinkContent.Collection(o.optString("title", "Playlist"), cover.ifEmpty { items.first().coverUrl }, items)
        }
        return LinkContent.Single(entryItem(o) ?: throw IllegalStateException("Nothing to download at this link"))
    }

    private fun entryItem(e: JSONObject): DownloadItem? {
        val id = e.optString("id")
        val ytId = id.takeIf { e.optString("ie_key", e.optString("extractor_key")).startsWith("Youtube") && it.length == 11 }
        val source = e.optString("webpage_url").ifEmpty { e.optString("url") }.ifEmpty {
            ytId?.let { "https://www.youtube.com/watch?v=$it" } ?: return null
        }
        val uploader = e.optString("channel").ifEmpty { e.optString("uploader") }
        val explicitArtist = e.optString("artist").ifEmpty { e.optString("creator") }
        val rawTitle = e.optString("track").ifEmpty { e.optString("title") }
        val (artist, title) = if (explicitArtist.isNotEmpty()) explicitArtist to rawTitle else splitTitle(rawTitle, uploader)
        val thumb = ytId?.let { "https://i.ytimg.com/vi/$it/maxresdefault.jpg" }
            ?: e.optString("thumbnail").ifEmpty {
                e.optJSONArray("thumbnails")?.let { t -> if (t.length() > 0) t.getJSONObject(t.length() - 1).optString("url") else "" } ?: ""
            }
        return DownloadItem(source, title, artist, e.optString("album"), thumb, (e.optDouble("duration", 0.0) * 1000).toLong())
    }

    companion object {
        private val SPOTIFY = Regex("""(?:open\.spotify\.com/(?:intl-[\w-]+/)?(?:embed/)?|spotify:)(track|album|playlist)[/:]([A-Za-z0-9]+)""")
        private val YT_ID = Regex("""(?:youtube\.com/(?:watch\?(?:.*&)?v=|shorts/|live/|embed/)|youtu\.be/)([\w-]{11})""")
        private val URL_RE = Regex("""https?://\S+""")

        /** The first link in shared text ("Listen to X on Spotify: https://…"). */
        fun findUrl(text: String): String? = URL_RE.find(text)?.value?.trimEnd('.', ',', ')', '"')
            ?: SPOTIFY.find(text)?.value

        fun spotifyRef(url: String): Pair<String, String>? =
            SPOTIFY.find(url)?.let { it.groupValues[1] to it.groupValues[2] }

        fun youtubeVideoId(url: String): String? = YT_ID.find(url)?.groupValues?.get(1)

        private fun isYoutubePlaylistPage(url: String) = "/playlist?" in url

        private val NOISE = Regex(
            """\s*[(\[][^)\]]*(official|video|audio|lyrics?|clip|visuali[sz]er|hd|4k|hq|mv|m/v|paroles)[^)\]]*[)\]]""",
            RegexOption.IGNORE_CASE,
        )

        /**
         * "Artist - Title (Official Video)" by "ArtistVEVO" -> ("Artist", "Title"). Without a
         * dash the channel is the artist ("Artist - Topic" channels give "Artist").
         */
        fun splitTitle(raw: String, channel: String): Pair<String, String> {
            val clean = raw.replace(NOISE, "").replace(Regex("\\s+"), " ").trim()
            val dash = Regex("""\s[-–—]\s""").find(clean)
            if (dash != null) {
                val a = clean.substring(0, dash.range.first).trim()
                val t = clean.substring(dash.range.last + 1).trim()
                if (a.isNotEmpty() && t.isNotEmpty()) return a to t
            }
            val artist = channel.removeSuffix(" - Topic").replace(Regex("VEVO$"), "").replace(Regex("(?i)\\s*official$"), "").trim()
            return artist to clean.ifEmpty { raw }
        }

        private fun get(url: String): String {
            val conn = URL(url).openConnection() as HttpURLConnection
            conn.connectTimeout = 15_000
            conn.readTimeout = 20_000
            conn.setRequestProperty("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36")
            conn.setRequestProperty("Accept-Language", "en")
            try {
                if (conn.responseCode !in 200..299) throw IllegalStateException("The site answered ${conn.responseCode}")
                return conn.inputStream.bufferedReader().readText()
            } finally {
                conn.disconnect()
            }
        }
    }
}
