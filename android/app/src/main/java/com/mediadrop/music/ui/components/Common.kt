package com.mediadrop.music.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Favorite
import androidx.compose.material.icons.rounded.FavoriteBorder
import androidx.compose.material.icons.rounded.FolderOpen
import androidx.compose.material.icons.rounded.GraphicEq
import androidx.compose.material.icons.rounded.MoreVert
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mediadrop.music.data.ScanProblem
import com.mediadrop.music.data.Track
import com.mediadrop.music.playback.PlayerState
import com.mediadrop.music.ui.theme.Accent
import com.mediadrop.music.ui.theme.Surface2
import com.mediadrop.music.ui.theme.TextSecondary

fun formatTime(ms: Long): String {
    val s = (ms / 1000).coerceAtLeast(0)
    return "%d:%02d".format(s / 60, s % 60)
}

fun formatTotal(ms: Long): String {
    val min = ms / 60000
    return if (min >= 60) "${min / 60} h ${min % 60} min" else "$min min"
}

@Composable
fun TrackRow(
    track: Track,
    isCurrent: Boolean,
    isPlaying: Boolean,
    liked: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    hidden: Boolean = false,
    /** Opens the song's "..." menu; no button when null. */
    onMore: (() -> Unit)? = null,
) {
    Row(
        modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .padding(start = 16.dp, end = if (onMore != null) 0.dp else 16.dp, top = 7.dp, bottom = 7.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        // Hidden songs stay listed (so they can be shown again), dimmed.
        val dim = if (hidden) Modifier.alpha(0.4f) else Modifier
        CoverImage(track.coverKey, Modifier.size(50.dp).then(dim), corner = 4.dp, seed = track.path)
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f).then(dim)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (isCurrent && isPlaying) {
                    Icon(Icons.Rounded.GraphicEq, null, tint = Accent, modifier = Modifier.size(16.dp))
                    Spacer(Modifier.width(4.dp))
                }
                Text(
                    track.title,
                    style = MaterialTheme.typography.bodyLarge,
                    fontWeight = FontWeight.Medium,
                    color = if (isCurrent) Accent else Color.White,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false)
                )
                if (hidden) {
                    Spacer(Modifier.width(6.dp))
                    Icon(
                        Icons.Rounded.VisibilityOff, "Hidden", tint = TextSecondary,
                        modifier = Modifier.size(14.dp)
                    )
                }
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (liked) {
                    Icon(Icons.Rounded.Favorite, null, tint = Accent, modifier = Modifier.size(12.dp))
                    Spacer(Modifier.width(4.dp))
                }
                Text(
                    track.artist,
                    style = MaterialTheme.typography.bodyMedium,
                    color = TextSecondary,
                    maxLines = 1, overflow = TextOverflow.Ellipsis
                )
            }
        }
        Spacer(Modifier.width(8.dp))
        Text(
            formatTime(track.durationMs), style = MaterialTheme.typography.bodySmall, color = TextSecondary,
            modifier = dim
        )
        if (onMore != null) {
            IconButton(onClick = onMore) {
                Icon(Icons.Rounded.MoreVert, "More options for ${track.title}", tint = TextSecondary)
            }
        }
    }
}

@Composable
fun MiniPlayer(
    state: PlayerState,
    track: Track?,
    onOpen: () -> Unit,
    onToggle: () -> Unit,
    liked: Boolean,
    onLike: () -> Unit,
) {
    if (track == null) return
    val base = rememberCoverColor(track.coverKey, Surface2)
    val bg = lerp(base, Color.Black, 0.45f)
    Box(
        Modifier
            .padding(horizontal = 8.dp, vertical = 4.dp)
            .fillMaxWidth()
            .clip(RoundedCornerShape(8.dp))
            .background(bg)
            .clickable(onClick = onOpen)
    ) {
        Row(Modifier.padding(8.dp), verticalAlignment = Alignment.CenterVertically) {
            CoverImage(track.coverKey, Modifier.size(42.dp), corner = 4.dp, seed = track.path)
            Spacer(Modifier.width(10.dp))
            Column(Modifier.weight(1f)) {
                Text(
                    track.title, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Bold,
                    color = Color.White, maxLines = 1, overflow = TextOverflow.Ellipsis
                )
                Text(
                    track.artist, style = MaterialTheme.typography.bodySmall, color = Color.White.copy(0.7f),
                    maxLines = 1, overflow = TextOverflow.Ellipsis
                )
            }
            IconButton(onClick = onLike) {
                Icon(
                    if (liked) Icons.Rounded.Favorite else Icons.Rounded.FavoriteBorder,
                    if (liked) "Unlike" else "Like", tint = if (liked) Accent else Color.White
                )
            }
            IconButton(onClick = onToggle) {
                Icon(
                    if (state.playWhenReady) Icons.Rounded.Pause else Icons.Rounded.PlayArrow,
                    if (state.playWhenReady) "Pause" else "Play",
                    tint = Color.White, modifier = Modifier.size(30.dp)
                )
            }
        }
        val progress = if (state.durationMs > 0) state.positionMs.toFloat() / state.durationMs else 0f
        Box(
            Modifier.align(Alignment.BottomStart).padding(horizontal = 8.dp).fillMaxWidth()
                .height(2.dp).clip(RoundedCornerShape(1.dp)).background(Color.White.copy(0.25f))
        ) {
            Box(
                Modifier.fillMaxWidth(progress.coerceIn(0f, 1f)).height(2.dp).background(Color.White)
            )
        }
    }
}

/** Shown when the folder is missing, empty or unreadable. */
@Composable
fun EmptyLibrary(root: String, problem: ScanProblem, onRescan: () -> Unit, onSettings: () -> Unit, onDownload: () -> Unit) {
    Column(
        Modifier.fillMaxSize().padding(32.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center
    ) {
        Box(
            Modifier.size(96.dp).clip(RoundedCornerShape(48.dp))
                .background(Brush.linearGradient(listOf(Accent, com.mediadrop.music.ui.theme.AccentDark))),
            contentAlignment = Alignment.Center
        ) {
            Icon(Icons.Rounded.FolderOpen, null, tint = Color.Black, modifier = Modifier.size(48.dp))
        }
        Spacer(Modifier.height(24.dp))
        Text(
            when (problem) {
                ScanProblem.FOLDER_MISSING -> "Music folder not found"
                ScanProblem.FOLDER_UNREADABLE -> "Can't read this folder"
                ScanProblem.NONE -> "No music yet"
            },
            style = MaterialTheme.typography.headlineSmall, textAlign = TextAlign.Center
        )
        Spacer(Modifier.height(12.dp))
        Text(
            if (problem == ScanProblem.FOLDER_UNREADABLE)
                "$root\n\nThis folder exists but Android does not let the app list it. " +
                        "Choose a folder inside Music/ or Download/ in Settings."
            else "Put your music in\n$root\n\nEach subfolder becomes a playlist. " +
                    "Supported: MP3, M4A, AAC, OGG, OPUS, FLAC, WAV.",
            style = MaterialTheme.typography.bodyMedium, color = TextSecondary, textAlign = TextAlign.Center
        )
        Spacer(Modifier.height(24.dp))
        Button(onClick = onDownload, colors = ButtonDefaults.buttonColors(containerColor = Accent)) {
            Text("Download a song", fontWeight = FontWeight.Bold)
        }
        Spacer(Modifier.height(8.dp))
        OutlinedButton(onClick = onRescan) { Text("Scan again", color = Color.White) }
        Spacer(Modifier.height(8.dp))
        OutlinedButton(onClick = onSettings) { Text("Change folder", color = Color.White) }
    }
}

fun songCount(n: Int) = if (n == 1) "1 song" else "$n songs"
