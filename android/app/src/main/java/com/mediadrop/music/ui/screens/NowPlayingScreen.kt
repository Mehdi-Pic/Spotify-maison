package com.mediadrop.music.ui.screens

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material.icons.rounded.Bedtime
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Lyrics
import androidx.compose.material3.TextButton
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.produceState
import androidx.compose.runtime.toMutableStateList
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.ui.text.style.TextAlign
import com.mediadrop.music.data.Lyrics
import com.mediadrop.music.playback.SleepTimer
import com.mediadrop.music.ui.components.DragHandle
import com.mediadrop.music.ui.components.REORDERABLE
import com.mediadrop.music.ui.components.SheetEdgeToEdge
import com.mediadrop.music.ui.components.draggedRow
import com.mediadrop.music.ui.components.rememberReorderState
import kotlinx.coroutines.delay
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.QueueMusic
import androidx.compose.material.icons.rounded.Favorite
import androidx.compose.material.icons.rounded.FavoriteBorder
import androidx.compose.material.icons.rounded.KeyboardArrowDown
import androidx.compose.material.icons.rounded.MoreVert
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Repeat
import androidx.compose.material.icons.rounded.RepeatOne
import androidx.compose.material.icons.rounded.Shuffle
import androidx.compose.material.icons.rounded.SkipNext
import androidx.compose.material.icons.rounded.SkipPrevious
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.media3.common.Player
import com.mediadrop.music.data.Track
import com.mediadrop.music.playback.PlayerState
import com.mediadrop.music.ui.components.CoverImage
import com.mediadrop.music.ui.components.TrackRow
import com.mediadrop.music.ui.components.formatTime
import com.mediadrop.music.ui.components.rememberCoverColor
import com.mediadrop.music.ui.theme.Accent
import com.mediadrop.music.ui.theme.Surface1
import com.mediadrop.music.ui.theme.TextSecondary

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NowPlayingScreen(
    state: PlayerState,
    track: Track,
    contextName: String?,
    liked: Boolean,
    tracks: Map<String, Track>,
    onClose: () -> Unit,
    onLike: () -> Unit,
    onToggle: () -> Unit,
    onNext: () -> Unit,
    onPrevious: () -> Unit,
    onSeek: (Long) -> Unit,
    onShuffle: () -> Unit,
    onRepeat: () -> Unit,
    onQueueItem: (String) -> Unit,
    onMore: () -> Unit,
    onArtist: () -> Unit,
    sleep: SleepTimer.State?,
    onSleepIn: (Int) -> Unit,
    onSleepEndOfSong: () -> Unit,
    onSleepCancel: () -> Unit,
    loadLyrics: suspend (Track) -> Lyrics,
    onQueueMove: (Int, Int) -> Unit,
    onQueueRemove: (Int) -> Unit,
    onQueueClear: () -> Unit,
) {
    val base = rememberCoverColor(track.coverKey, Color(0xFF4A4A4A))
    val top by animateColorAsState(base, tween(600), label = "np")
    var showQueue by remember { mutableStateOf(false) }
    var showSleep by remember { mutableStateOf(false) }
    var showLyrics by remember { mutableStateOf(false) }

    Box(
        Modifier.fillMaxSize()
            .background(Brush.verticalGradient(0f to top, 0.75f to Color(0xFF0B0B0F)))
            .clickable(enabled = false) {}
    ) {
        Column(
            Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().padding(horizontal = 24.dp)
        ) {
            Row(Modifier.fillMaxWidth().padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                IconButton(onClick = onClose) {
                    Icon(Icons.Rounded.KeyboardArrowDown, "Close", modifier = Modifier.size(32.dp))
                }
                // Same width as the two buttons on the right, so the title stays centred.
                Spacer(Modifier.size(48.dp))
                Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
                    Text(
                        if (contextName != null) "PLAYING FROM PLAYLIST" else "NOW PLAYING",
                        style = MaterialTheme.typography.labelSmall, color = Color.White.copy(0.8f)
                    )
                    if (contextName != null) Text(
                        contextName, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Bold,
                        maxLines = 1, overflow = TextOverflow.Ellipsis
                    )
                }
                IconButton(onClick = { showQueue = true }) {
                    Icon(Icons.AutoMirrored.Rounded.QueueMusic, "Queue")
                }
                IconButton(onClick = onMore) {
                    Icon(Icons.Rounded.MoreVert, "More options for ${track.title}")
                }
            }
            if (showLyrics) {
                Box(Modifier.weight(1f).fillMaxWidth().padding(vertical = 12.dp)) {
                    LyricsPanel(track, state, loadLyrics, onSeek)
                }
            } else {
                Spacer(Modifier.weight(1f))
                CoverImage(
                    track.coverKey,
                    Modifier.fillMaxWidth().aspectRatio(1f).shadow(30.dp, clip = false),
                    corner = 8.dp, seed = track.path
                )
                Spacer(Modifier.weight(1f))
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(
                        track.title, style = MaterialTheme.typography.headlineSmall,
                        maxLines = 1, overflow = TextOverflow.Ellipsis
                    )
                    Text(
                        track.artist, style = MaterialTheme.typography.bodyLarge, color = Color.White.copy(0.7f),
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.clickable(onClick = onArtist),
                    )
                }
                IconButton(onClick = onLike) {
                    Icon(
                        if (liked) Icons.Rounded.Favorite else Icons.Rounded.FavoriteBorder,
                        if (liked) "Unlike" else "Like",
                        tint = if (liked) Accent else Color.White, modifier = Modifier.size(28.dp)
                    )
                }
            }
            Spacer(Modifier.height(12.dp))
            SeekBar(state, track, onSeek)
            Row(
                Modifier.fillMaxWidth().padding(vertical = 8.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                IconButton(onClick = onShuffle) {
                    Icon(
                        Icons.Rounded.Shuffle, "Shuffle",
                        tint = if (state.shuffle) Accent else Color.White, modifier = Modifier.size(26.dp)
                    )
                }
                IconButton(onClick = onPrevious, modifier = Modifier.size(56.dp)) {
                    Icon(Icons.Rounded.SkipPrevious, "Previous", modifier = Modifier.size(42.dp))
                }
                FilledIconButton(
                    onClick = onToggle, modifier = Modifier.size(70.dp), shape = CircleShape,
                    colors = IconButtonDefaults.filledIconButtonColors(
                        containerColor = Color.White, contentColor = Color.Black
                    )
                ) {
                    Icon(
                        if (state.playWhenReady) Icons.Rounded.Pause else Icons.Rounded.PlayArrow,
                        if (state.playWhenReady) "Pause" else "Play", modifier = Modifier.size(40.dp)
                    )
                }
                IconButton(onClick = onNext, modifier = Modifier.size(56.dp)) {
                    Icon(Icons.Rounded.SkipNext, "Next", modifier = Modifier.size(42.dp))
                }
                IconButton(onClick = onRepeat) {
                    Icon(
                        if (state.repeatMode == Player.REPEAT_MODE_ONE) Icons.Rounded.RepeatOne else Icons.Rounded.Repeat,
                        "Repeat",
                        tint = if (state.repeatMode == Player.REPEAT_MODE_OFF) Color.White else Accent,
                        modifier = Modifier.size(26.dp)
                    )
                }
            }
            // Sleep timer and lyrics.
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = { showSleep = true }) {
                    Icon(Icons.Rounded.Bedtime, null, tint = if (sleep != null) Accent else Color.White, modifier = Modifier.size(22.dp))
                    if (sleep != null) {
                        Spacer(Modifier.width(6.dp))
                        Text(sleepLabel(sleep), color = Accent, style = MaterialTheme.typography.bodySmall)
                    }
                }
                Spacer(Modifier.weight(1f))
                TextButton(onClick = { showLyrics = !showLyrics }) {
                    Icon(Icons.Rounded.Lyrics, null, tint = if (showLyrics) Accent else Color.White, modifier = Modifier.size(22.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Lyrics", color = if (showLyrics) Accent else Color.White, style = MaterialTheme.typography.bodySmall)
                }
            }
            Spacer(Modifier.height(12.dp))
        }
    }

    if (showSleep) SleepSheet(
        sleep = sleep,
        onDismiss = { showSleep = false },
        onIn = { showSleep = false; onSleepIn(it) },
        onEndOfSong = { showSleep = false; onSleepEndOfSong() },
        onCancel = { showSleep = false; onSleepCancel() },
    )

    if (showQueue) {
        ModalBottomSheet(
            onDismissRequest = { showQueue = false },
            sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
            containerColor = Surface1,
        ) {
            SheetEdgeToEdge()
            QueueList(track, state, liked, tracks, onQueueItem, onQueueMove, onQueueRemove, onQueueClear)
        }
    }
}

/** Now playing and next up: drag the handles to reorder, x to remove. */
@Composable
private fun QueueList(
    track: Track,
    state: PlayerState,
    liked: Boolean,
    tracks: Map<String, Track>,
    onQueueItem: (String) -> Unit,
    onMove: (Int, Int) -> Unit,
    onRemove: (Int) -> Unit,
    onClear: () -> Unit,
) {
    // Local copy, reordered live while dragging; the player gets the move when the row is dropped.
    // Each row is keyed by its queue index, stable while the queue is not edited.
    val items = remember(state.upNext, state.upNextIndices) {
        state.upNextIndices.zip(state.upNext).toMutableStateList()
    }
    var dragFrom by remember { mutableStateOf(-1) }
    val list = rememberLazyListState()
    val reorder = rememberReorderState(
        list,
        onMove = { from, to ->
            val a = items.indexOfFirst { "q${it.first}" == from }
            val b = items.indexOfFirst { "q${it.first}" == to }
            if (a >= 0 && b >= 0) {
                if (dragFrom < 0) dragFrom = a
                items.add(b, items.removeAt(a))
            }
        },
        onDrop = { key ->
            val to = items.indexOfFirst { "q${it.first}" == key }
            if (dragFrom >= 0 && to >= 0 && dragFrom != to) onMove(dragFrom, to)
            dragFrom = -1
        },
    )
    LazyColumn(Modifier.fillMaxWidth().navigationBarsPadding().padding(bottom = 16.dp), state = list) {
        item { QueueHeader("Now playing") }
        item { TrackRow(track, true, state.isPlaying, liked, onClick = {}) }
        if (items.isNotEmpty()) item {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f)) { QueueHeader("Next up • ${items.size}") }
                TextButton(onClick = onClear, modifier = Modifier.padding(end = 8.dp)) { Text("Clear", color = TextSecondary) }
            }
        }
        itemsIndexed(items, key = { _, it -> "q${it.first}" }, contentType = { _, _ -> REORDERABLE }) { pos, (_, path) ->
            val key = "q${items[pos].first}"
            val t = tracks[path]
            Row(
                Modifier.fillMaxWidth().draggedRow(reorder, key).background(Surface1),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (t != null) TrackRow(t, false, false, false, onClick = { onQueueItem(path) }, modifier = Modifier.weight(1f))
                else Text(path.substringAfterLast('/'), modifier = Modifier.weight(1f).padding(16.dp))
                IconButton(onClick = { items.removeAt(pos); onRemove(pos) }) {
                    Icon(Icons.Rounded.Close, "Remove from queue", tint = TextSecondary)
                }
                DragHandle(reorder, key)
            }
        }
    }
}

private fun sleepLabel(s: SleepTimer.State): String = when (s) {
    SleepTimer.State.EndOfSong -> "End of song"
    is SleepTimer.State.At -> {
        val left = ((s.endsAt - System.currentTimeMillis()) / 60_000).coerceAtLeast(0) + 1
        if (left >= 60) "${left / 60} h ${left % 60} min" else "$left min"
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SleepSheet(
    sleep: SleepTimer.State?,
    onDismiss: () -> Unit,
    onIn: (Int) -> Unit,
    onEndOfSong: () -> Unit,
    onCancel: () -> Unit,
) {
    // Refresh the "x min left" line.
    val now by produceState(System.currentTimeMillis()) { while (true) { delay(15_000); value = System.currentTimeMillis() } }
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        containerColor = Surface1,
    ) {
        SheetEdgeToEdge()
        Column(Modifier.fillMaxWidth().navigationBarsPadding().padding(bottom = 12.dp)) {
            Text("Sleep timer", style = MaterialTheme.typography.titleLarge, modifier = Modifier.padding(horizontal = 20.dp))
            if (sleep != null) {
                now.let { }
                Text(
                    "Music stops: " + sleepLabel(sleep).let { if (sleep is SleepTimer.State.At) "in $it" else "at the end of this song" },
                    color = Accent, modifier = Modifier.padding(horizontal = 20.dp, vertical = 4.dp),
                )
            }
            Spacer(Modifier.height(8.dp))
            listOf(5, 15, 30, 45, 60, 90).forEach { m ->
                SheetRow(if (m < 60) "$m minutes" else if (m == 60) "1 hour" else "1 h 30") { onIn(m) }
            }
            SheetRow("End of this song", onClick = onEndOfSong)
            if (sleep != null) SheetRow("Turn off timer", Color(0xFFF15E6C), onCancel)
        }
    }
}

@Composable
private fun SheetRow(label: String, color: Color = Color.White, onClick: () -> Unit) {
    Text(
        label, color = color, style = MaterialTheme.typography.bodyLarge,
        modifier = Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 20.dp, vertical = 14.dp),
    )
}

/** Synced lyrics follow the song (tap a line to jump there); plain lyrics just scroll. */
@Composable
private fun LyricsPanel(track: Track, state: PlayerState, load: suspend (Track) -> Lyrics, onSeek: (Long) -> Unit) {
    val lyrics by produceState<Lyrics?>(null, track.key) { value = load(track) }
    val list = rememberLazyListState()
    when (val l = lyrics) {
        null -> CenterNote("Looking for lyrics…")
        Lyrics.NotFound -> CenterNote("No lyrics found for this song")
        Lyrics.Instrumental -> CenterNote("Instrumental")
        is Lyrics.Failed -> CenterNote("Lyrics unavailable: ${l.reason}")
        is Lyrics.Plain -> LazyColumn(Modifier.fillMaxSize()) {
            item {
                Text(l.text, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold, lineHeight = MaterialTheme.typography.titleLarge.lineHeight * 1.2f)
            }
        }
        is Lyrics.Synced -> {
            val current = l.lines.indexOfLast { it.timeMs <= state.positionMs + 300 }
            LaunchedEffect(current) {
                if (current >= 0) list.animateScrollToItem((current - 2).coerceAtLeast(0))
            }
            LazyColumn(Modifier.fillMaxSize(), state = list) {
                itemsIndexed(l.lines) { i, line ->
                    Text(
                        line.text.ifEmpty { "\u266A" },
                        style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold,
                        color = when {
                            i == current -> Color.White
                            i < current -> Color.White.copy(alpha = 0.45f)
                            else -> Color.White.copy(alpha = 0.35f)
                        },
                        modifier = Modifier.fillMaxWidth().clickable { onSeek(line.timeMs) }.padding(vertical = 6.dp),
                    )
                }
                item { Spacer(Modifier.height(120.dp)) }
            }
        }
    }
}

@Composable
private fun CenterNote(text: String) {
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Text(text, color = Color.White.copy(alpha = 0.7f), textAlign = TextAlign.Center)
    }
}

@Composable
private fun QueueHeader(text: String) {
    Text(
        text, style = MaterialTheme.typography.titleMedium,
        modifier = Modifier.padding(start = 16.dp, top = 12.dp, bottom = 6.dp)
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SeekBar(state: PlayerState, track: Track, onSeek: (Long) -> Unit) {
    val duration = state.durationMs.takeIf { it > 0 } ?: track.durationMs
    var dragging by remember { mutableStateOf(false) }
    var dragValue by remember { mutableFloatStateOf(0f) }
    val fraction = if (dragging) dragValue
    else if (duration > 0) (state.positionMs.toFloat() / duration).coerceIn(0f, 1f) else 0f
    Slider(
        value = fraction,
        onValueChange = { dragging = true; dragValue = it },
        onValueChangeFinished = {
            onSeek((dragValue * duration).toLong())
            dragging = false
        },
        colors = SliderDefaults.colors(thumbColor = Color.White),
        thumb = {
            Box(Modifier.size(if (dragging) 16.dp else 12.dp).background(Color.White, CircleShape))
        },
        track = { s ->
            val f = if (s.valueRange.endInclusive > 0f) s.value / s.valueRange.endInclusive else 0f
            Box(
                Modifier.fillMaxWidth().height(4.dp)
                    .background(Color.White.copy(alpha = 0.25f), RoundedCornerShape(2.dp))
            ) {
                Box(
                    Modifier.fillMaxWidth(f.coerceIn(0f, 1f)).height(4.dp)
                        .background(Color.White, RoundedCornerShape(2.dp))
                )
            }
        },
        modifier = Modifier.fillMaxWidth().height(28.dp)
    )
    val pos = (fraction * duration).toLong()
    Row(Modifier.fillMaxWidth()) {
        Text(formatTime(pos), style = MaterialTheme.typography.bodySmall, color = TextSecondary)
        Spacer(Modifier.weight(1f).width(1.dp))
        Text("-" + formatTime(duration - pos), style = MaterialTheme.typography.bodySmall, color = TextSecondary)
    }
}
