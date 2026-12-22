package com.mediadrop.music.ui.components

import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.CheckCircle
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.ErrorOutline
import androidx.compose.material.icons.rounded.LibraryMusic
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.KeyboardArrowDown
import androidx.compose.material.icons.rounded.MusicNote
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.mediadrop.music.data.DownloadItem
import com.mediadrop.music.data.SongResult
import com.mediadrop.music.download.DownloadJob
import com.mediadrop.music.download.DownloadTarget
import com.mediadrop.music.download.JobState
import com.mediadrop.music.download.Look
import com.mediadrop.music.ui.DlPreview
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Link
import androidx.compose.material.icons.rounded.Schedule
import androidx.compose.material.icons.rounded.Block
import com.mediadrop.music.ui.theme.Accent
import com.mediadrop.music.ui.theme.Surface1
import com.mediadrop.music.ui.theme.Surface2
import com.mediadrop.music.ui.theme.Surface3
import com.mediadrop.music.ui.theme.TextSecondary
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.net.HttpURLConnection
import java.net.URL

private val Warning = Color(0xFFFFB74D)

/** Covers of search results, fetched from the web. */
private object WebCovers {
    private val cache = LruCache<String, ImageBitmap>(40)

    fun peek(url: String): ImageBitmap? = cache.get(url)

    suspend fun load(url: String): ImageBitmap? = peek(url) ?: withContext(Dispatchers.IO) {
        runCatching {
            val conn = URL(url).openConnection() as HttpURLConnection
            conn.connectTimeout = 10_000; conn.readTimeout = 15_000
            try {
                conn.inputStream.use { BitmapFactory.decodeStream(it) }?.asImageBitmap()
            } finally {
                conn.disconnect()
            }
        }.getOrNull()?.also { cache.put(url, it) }
    }
}

@Composable
private fun WebCover(url: String, size: Dp, corner: Dp) {
    val image by produceState(if (url.isEmpty()) null else WebCovers.peek(url), url) {
        if (url.isNotEmpty()) value = WebCovers.load(url)
    }
    Box(
        Modifier.size(size).clip(RoundedCornerShape(corner)).background(Surface3),
        contentAlignment = Alignment.Center,
    ) {
        val img = image
        if (img != null) Image(img, null, Modifier.size(size), contentScale = ContentScale.Crop)
        else Icon(Icons.Rounded.MusicNote, null, tint = TextSecondary, modifier = Modifier.size(size / 2.5f))
    }
}

private fun SongResult.details() = listOf(artist, album, duration).filter { it.isNotBlank() }.joinToString(" • ")

private val Red = Color(0xFFF15E6C)

/**
 * "Download a song": type a name or paste a link (Spotify, YouTube…), check the title, artist and
 * cover (or the list of a playlist), choose where it goes, download. Downloads run in the
 * background and are listed at the bottom.
 */
@Composable
fun DownloadDialog(
    query: String,
    onQuery: (String, Boolean) -> Unit,
    searching: Boolean,
    searchError: String?,
    results: List<SongResult>,
    preview: DlPreview,
    /** The playlists that already hold a song (title, artist); empty when the library lacks it. */
    existing: (String, String) -> List<String>,
    onSelect: (SongResult) -> Unit,
    targets: List<DownloadTarget>,
    target: DownloadTarget,
    onTarget: (DownloadTarget) -> Unit,
    jobs: List<DownloadJob>,
    onDownload: () -> Unit,
    onCancelJob: (Long) -> Unit,
    onRetryJob: (Long) -> Unit,
    onCancelAll: () -> Unit,
    onClearFinished: () -> Unit,
    onDismiss: () -> Unit,
) {
    val keyboard = LocalSoftwareKeyboardController.current
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { if (query.isEmpty() && jobs.isEmpty()) runCatching { focus.requestFocus() } }

    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(
            Modifier.fillMaxWidth(0.94f).heightIn(max = 760.dp).imePadding(),
            shape = RoundedCornerShape(16.dp), color = Surface1, contentColor = Color.White,
        ) {
            Column(Modifier.padding(16.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        "Download music", style = MaterialTheme.typography.titleLarge,
                        fontWeight = FontWeight.Bold, modifier = Modifier.weight(1f),
                    )
                    IconButton(onClick = onDismiss) { Icon(Icons.Rounded.Close, "Close") }
                }
                Spacer(Modifier.height(8.dp))
                OutlinedTextField(
                    value = query,
                    onValueChange = { onQuery(it, false) },
                    modifier = Modifier.fillMaxWidth().focusRequester(focus),
                    placeholder = { Text("Song name, or a Spotify / YouTube link") },
                    leadingIcon = { Icon(Icons.Rounded.Search, null) },
                    trailingIcon = {
                        if (query.isNotEmpty()) IconButton(onClick = { onQuery("", false) }) {
                            Icon(Icons.Rounded.Close, "Clear")
                        }
                    },
                    singleLine = true,
                    shape = RoundedCornerShape(10.dp),
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                    keyboardActions = KeyboardActions(onSearch = { keyboard?.hide(); onQuery(query, true) }),
                    colors = OutlinedTextFieldDefaults.colors(
                        focusedBorderColor = Accent, cursorColor = Accent, unfocusedBorderColor = Surface3,
                    ),
                )
                Box(Modifier.fillMaxWidth().height(4.dp).padding(top = 2.dp)) {
                    if (searching) LinearProgressIndicator(Modifier.fillMaxWidth(), color = Accent, trackColor = Surface2)
                }

                Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState())) {
                    when (preview) {
                        DlPreview.None -> if (jobs.isEmpty() || searchError != null) Text(
                            searchError ?: "Type the name of a song: the best match shows here with its cover, " +
                            "so you can check it before downloading.\n\nOr paste a link: a Spotify song, album or " +
                            "playlist, a YouTube video or playlist. “Share” in those apps works too.",
                            color = TextSecondary, style = MaterialTheme.typography.bodyMedium,
                            textAlign = TextAlign.Center,
                            modifier = Modifier.fillMaxWidth().padding(vertical = 28.dp, horizontal = 8.dp),
                        )
                        is DlPreview.Reading -> Row(
                            Modifier.fillMaxWidth().padding(vertical = 28.dp),
                            horizontalArrangement = Arrangement.Center, verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Icon(Icons.Rounded.Link, null, tint = TextSecondary, modifier = Modifier.size(18.dp))
                            Spacer(Modifier.width(8.dp))
                            Text("Reading the link…", color = TextSecondary)
                        }
                        is DlPreview.LinkFailed -> Text(
                            "Couldn't read this link: ${preview.reason}",
                            color = Red, textAlign = TextAlign.Center,
                            modifier = Modifier.fillMaxWidth().padding(vertical = 28.dp, horizontal = 8.dp),
                        )
                        is DlPreview.Song -> SongPreview(
                            preview.item, existing(preview.item.title, preview.item.artist),
                            results.filter { it.videoId != preview.item.source?.substringAfter("v=") }
                                .takeIf { !preview.fromLink }.orEmpty(),
                            existing, onSelect,
                        )
                        is DlPreview.Collection -> CollectionPreview(preview, existing)
                    }
                    if (jobs.isNotEmpty()) Downloads(jobs, onCancelJob, onRetryJob, onCancelAll, onClearFinished)
                }

                val item = (preview as? DlPreview.Song)?.item
                val collection = (preview as? DlPreview.Collection)?.content
                if (item != null || collection != null) {
                    Spacer(Modifier.height(12.dp))
                    TargetPicker(targets, target, onTarget)
                    Spacer(Modifier.height(8.dp))
                    val label = when {
                        collection != null ->
                            if (target is DownloadTarget.AppPlaylist || target is DownloadTarget.NewAppPlaylist) "Get ${collection.items.size} songs"
                            else "Download ${collection.items.size} songs"
                        existing(item!!.title, item.artist).isEmpty() -> "Download"
                        target is DownloadTarget.AppPlaylist -> "Add to ${target.name}"
                        else -> "Download anyway"
                    }
                    Button(
                        onClick = { keyboard?.hide(); onDownload() },
                        enabled = collection == null || collection.items.isNotEmpty(),
                        modifier = Modifier.fillMaxWidth().height(48.dp),
                        colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = Color.Black),
                    ) { Text(label, fontWeight = FontWeight.Bold) }
                }
            }
        }
    }
}

@Composable
private fun SongPreview(
    item: DownloadItem,
    where: List<String>,
    others: List<SongResult>,
    existing: (String, String) -> List<String>,
    onSelect: (SongResult) -> Unit,
) {
    Column(
        Modifier.fillMaxWidth().padding(top = 12.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        WebCover(item.coverUrl, 200.dp, 8.dp)
        Spacer(Modifier.height(12.dp))
        Text(
            item.title, style = MaterialTheme.typography.titleLarge,
            fontWeight = FontWeight.Bold, textAlign = TextAlign.Center,
            maxLines = 2, overflow = TextOverflow.Ellipsis,
        )
        Text(
            item.artist, style = MaterialTheme.typography.titleMedium,
            color = TextSecondary, textAlign = TextAlign.Center,
            maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
        val extra = listOf(item.album, if (item.durationMs > 0) formatTime(item.durationMs) else "").filter { it.isNotBlank() }
        if (extra.isNotEmpty()) Text(
            extra.joinToString(" • "), style = MaterialTheme.typography.bodySmall,
            color = TextSecondary, textAlign = TextAlign.Center, maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        if (where.isNotEmpty()) {
            Spacer(Modifier.height(10.dp))
            Row(
                Modifier.clip(RoundedCornerShape(8.dp)).background(Warning.copy(alpha = 0.15f))
                    .padding(horizontal = 12.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(Icons.Rounded.LibraryMusic, null, tint = Warning, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(8.dp))
                Text(
                    "Already in " + where.joinToString(", "),
                    color = Warning, style = MaterialTheme.typography.bodyMedium,
                    fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
    if (others.isNotEmpty()) {
        Spacer(Modifier.height(16.dp))
        Text("Not this one?", style = MaterialTheme.typography.titleSmall, color = TextSecondary)
        Spacer(Modifier.height(4.dp))
        others.forEach { song ->
            Row(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(6.dp))
                    .clickable { onSelect(song) }.padding(vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                WebCover(song.coverUrl, 44.dp, 4.dp)
                Spacer(Modifier.width(12.dp))
                Column(Modifier.weight(1f)) {
                    Text(song.title, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(
                        song.details(), style = MaterialTheme.typography.bodySmall,
                        color = TextSecondary, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                    if (existing(song.title, song.artist).isNotEmpty()) Text(
                        "Already in your library", style = MaterialTheme.typography.labelSmall,
                        color = Warning, maxLines = 1,
                    )
                }
            }
        }
    }
}

@Composable
private fun CollectionPreview(preview: DlPreview.Collection, existing: (String, String) -> List<String>) {
    val c = preview.content
    val have = remember(c) { c.items.map { existing(it.title, it.artist).isNotEmpty() } }
    Row(Modifier.fillMaxWidth().padding(top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        WebCover(c.coverUrl, 96.dp, 6.dp)
        Spacer(Modifier.width(14.dp))
        Column(Modifier.weight(1f)) {
            Text(c.name, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text("${c.items.size} songs", color = TextSecondary, style = MaterialTheme.typography.bodyMedium)
            val n = have.count { it }
            if (n > 0) Text(
                if (n == c.items.size) "All already in your library" else "$n already in your library",
                color = Warning, style = MaterialTheme.typography.bodySmall,
            )
        }
    }
    if (c.total > c.items.size) Text(
        "Spotify only shows the first ${c.items.size} of ${c.total} songs of a playlist.",
        color = TextSecondary, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(top = 8.dp),
    )
    Spacer(Modifier.height(10.dp))
    c.items.forEachIndexed { i, it ->
        Row(Modifier.fillMaxWidth().padding(vertical = 5.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("${i + 1}", color = TextSecondary, style = MaterialTheme.typography.bodySmall, modifier = Modifier.width(28.dp))
            Column(Modifier.weight(1f)) {
                Text(it.title, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
                Text(it.artist, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall, color = TextSecondary)
            }
            if (have[i]) Icon(Icons.Rounded.LibraryMusic, "In your library", tint = Warning, modifier = Modifier.size(16.dp))
        }
    }
}

@Composable
private fun Downloads(
    jobs: List<DownloadJob>,
    onCancel: (Long) -> Unit,
    onRetry: (Long) -> Unit,
    onCancelAll: () -> Unit,
    onClearFinished: () -> Unit,
) {
    Spacer(Modifier.height(18.dp))
    Row(verticalAlignment = Alignment.CenterVertically) {
        val left = jobs.count { !it.finished }
        Text(
            if (left > 0) "Downloads • $left left" else "Downloads",
            style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f),
        )
        if (left > 1) TextButton(onClick = onCancelAll) { Text("Cancel all", color = Red) }
        if (jobs.any { it.finished }) TextButton(onClick = onClearFinished) { Text("Clear", color = TextSecondary) }
    }
    jobs.asReversed().forEach { job ->
        Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            val (icon, tint) = when (job.state) {
                is JobState.Done -> Icons.Rounded.CheckCircle to Accent
                is JobState.Skipped -> Icons.Rounded.LibraryMusic to Warning
                is JobState.Failed -> Icons.Rounded.ErrorOutline to Red
                JobState.Cancelled -> Icons.Rounded.Block to TextSecondary
                JobState.Queued -> Icons.Rounded.Schedule to TextSecondary
                is JobState.Running -> Icons.Rounded.Download to Accent
            }
            Icon(icon, null, tint = tint, modifier = Modifier.size(20.dp))
            Spacer(Modifier.width(10.dp))
            Column(Modifier.weight(1f)) {
                Text(
                    listOf(job.item.title, job.item.artist).filter { it.isNotBlank() }.joinToString(" • "),
                    maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium,
                )
                val album = when (val a = job.album) {
                    Look.Off -> ""
                    Look.Looking -> " • looking up the album"
                    Look.Later -> " • album still being looked up"
                    is Look.Written -> " • album: ${a.what}"
                }
                when (val st = job.state) {
                    is JobState.Running -> {
                        Text(st.stage + album, color = TextSecondary, style = MaterialTheme.typography.bodySmall, maxLines = 1)
                        Spacer(Modifier.height(4.dp))
                        if (st.progress <= 0f) LinearProgressIndicator(Modifier.fillMaxWidth(), color = Accent, trackColor = Surface2)
                        else LinearProgressIndicator({ st.progress }, Modifier.fillMaxWidth(), color = Accent, trackColor = Surface2)
                    }
                    else -> Text(
                        when (st) {
                            JobState.Queued -> "Waiting • ${job.target.name}"
                            is JobState.Done -> "Added to ${job.target.name}$album"
                            is JobState.Skipped -> st.reason
                            is JobState.Failed -> st.reason
                            JobState.Cancelled -> "Cancelled"
                            else -> ""
                        },
                        color = if (st is JobState.Failed) Red else TextSecondary,
                        style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            when {
                job.state is JobState.Failed -> IconButton(onClick = { onRetry(job.id) }) { Icon(Icons.Rounded.Refresh, "Retry") }
                !job.finished -> IconButton(onClick = { onCancel(job.id) }) { Icon(Icons.Rounded.Close, "Cancel", tint = TextSecondary) }
            }
        }
    }
}

@Composable
private fun TargetPicker(targets: List<DownloadTarget>, current: DownloadTarget, onTarget: (DownloadTarget) -> Unit) {
    var open by remember { mutableStateOf(false) }
    fun label(t: DownloadTarget) = when (t) {
        is DownloadTarget.NewAppPlaylist -> "New playlist: ${t.name}"
        else -> t.name
    }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        Text("Save to", color = TextSecondary, style = MaterialTheme.typography.bodyMedium)
        Box {
            TextButton(onClick = { open = true }) {
                Icon(
                    if (current is DownloadTarget.Folder) Icons.Rounded.Folder else Icons.Rounded.LibraryMusic,
                    null, tint = Accent, modifier = Modifier.size(18.dp),
                )
                Spacer(Modifier.width(6.dp))
                Text(label(current), color = Color.White, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Icon(Icons.Rounded.KeyboardArrowDown, null, tint = Color.White)
            }
            DropdownMenu(expanded = open, onDismissRequest = { open = false }, containerColor = Surface2) {
                targets.forEach { t ->
                    DropdownMenuItem(
                        leadingIcon = {
                            Icon(
                                if (t is DownloadTarget.Folder) Icons.Rounded.Folder else Icons.Rounded.LibraryMusic,
                                null, tint = TextSecondary, modifier = Modifier.size(18.dp),
                            )
                        },
                        text = { Text(label(t), color = if (t == current) Accent else Color.White) },
                        onClick = { open = false; onTarget(t) },
                    )
                }
            }
        }
    }
}
