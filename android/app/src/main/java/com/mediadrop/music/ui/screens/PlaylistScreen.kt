package com.mediadrop.music.ui.screens

import androidx.compose.animation.animateColorAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material.icons.automirrored.rounded.Sort
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.Edit
import androidx.compose.material.icons.rounded.MoreVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.TextButton
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.toMutableStateList
import com.mediadrop.music.ui.SortMode
import com.mediadrop.music.ui.ViewKind
import com.mediadrop.music.ui.components.DragHandle
import com.mediadrop.music.ui.components.NameDialog
import com.mediadrop.music.ui.components.REORDERABLE
import com.mediadrop.music.ui.components.draggedRow
import com.mediadrop.music.ui.components.rememberReorderState
import com.mediadrop.music.ui.theme.Surface1
import com.mediadrop.music.ui.theme.Surface2
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Shuffle
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.mediadrop.music.data.ALL_SONGS_ID
import com.mediadrop.music.data.LIKED_ID
import com.mediadrop.music.data.Track
import com.mediadrop.music.playback.PlayerState
import com.mediadrop.music.ui.PlaylistView
import com.mediadrop.music.ui.components.songCount
import com.mediadrop.music.ui.components.TrackRow
import com.mediadrop.music.ui.components.formatTotal
import com.mediadrop.music.ui.components.rememberCoverColor
import com.mediadrop.music.ui.theme.Accent
import com.mediadrop.music.ui.theme.TextSecondary

@Composable
fun PlaylistScreen(
    playlist: PlaylistView,
    player: PlayerState,
    isPlayingThis: Boolean,
    liked: Set<String>,
    shuffle: Boolean,
    onShuffle: () -> Unit,
    onPlayAll: (random: Boolean) -> Unit,
    onPlay: (index: Int) -> Unit,
    onMore: (Track) -> Unit,
    onTogglePlay: () -> Unit,
    onBack: () -> Unit,
    contentPadding: PaddingValues,
    onSort: (SortMode) -> Unit,
    /** Playlists made in the app only. */
    onRename: ((String) -> Unit)? = null,
    onDelete: (() -> Unit)? = null,
    onReorder: ((fromKey: String, toKey: String) -> Unit)? = null,
) {
    var menuOpen by remember { mutableStateOf(false) }
    var sortOpen by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf(false) }
    // Drag and drop in a playlist of the app, in its own order.
    val canReorder = onReorder != null && playlist.sort == SortMode.Custom
    val rows = remember(playlist.rows) { playlist.rows.toMutableStateList() }
    var dragFrom by remember { mutableStateOf<String?>(null) }
    val list = rememberLazyListState()
    val reorder = rememberReorderState(
        list,
        onMove = { from, to ->
            val a = rows.indexOfFirst { it.path == from }
            val b = rows.indexOfFirst { it.path == to }
            if (a >= 0 && b >= 0) {
                if (dragFrom == null) dragFrom = rows[a].key
                // The song lands where the target was: before it going up, after it going down.
                rows.add(b, rows.removeAt(a))
            }
        },
        onDrop = { key ->
            val i = rows.indexOfFirst { it.path == key }
            val from = dragFrom
            dragFrom = null
            if (from == null || i < 0) return@rememberReorderState
            val before = playlist.rows.indexOfFirst { it.key == from }
            if (before == i) return@rememberReorderState
            // The song now takes the place of the one that was at index i.
            onReorder?.invoke(from, playlist.rows[i].key)
        },
    )
    val coverColor = when (playlist.id) {
        LIKED_ID -> Color(0xFF6D4FD8)
        ALL_SONGS_ID -> Color(0xFF4338CA)
        com.mediadrop.music.data.RECENT_ADDED_ID -> Color(0xFF1E6FD9)
        com.mediadrop.music.data.MOST_PLAYED_ID -> Color(0xFFD9541E)
        else -> rememberCoverColor(playlist.coverKeys.firstOrNull(), Color(0xFF404040))
    }
    val top by animateColorAsState(coverColor, label = "header")

    LazyColumn(Modifier.fillMaxSize(), contentPadding = contentPadding, state = list) {
        item {
            Box(
                Modifier.fillMaxWidth().background(
                    Brush.verticalGradient(listOf(top.copy(alpha = 0.85f), MaterialTheme.colorScheme.background))
                )
            ) {
                Column(Modifier.statusBarsPadding().padding(bottom = 8.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        IconButton(onClick = onBack, modifier = Modifier.padding(4.dp)) {
                            Icon(Icons.AutoMirrored.Rounded.ArrowBack, "Back")
                        }
                        Spacer(Modifier.weight(1f))
                        if (onRename != null || onDelete != null) Box {
                            IconButton(onClick = { menuOpen = true }, modifier = Modifier.padding(4.dp)) {
                                Icon(Icons.Rounded.MoreVert, "Playlist options")
                            }
                            DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }, containerColor = Surface2) {
                                if (onRename != null) DropdownMenuItem(
                                    leadingIcon = { Icon(Icons.Rounded.Edit, null) },
                                    text = { Text("Rename") }, onClick = { menuOpen = false; renaming = true },
                                )
                                if (onDelete != null) DropdownMenuItem(
                                    leadingIcon = { Icon(Icons.Rounded.Delete, null, tint = Color(0xFFF15E6C)) },
                                    text = { Text("Delete playlist", color = Color(0xFFF15E6C)) },
                                    onClick = { menuOpen = false; deleting = true },
                                )
                            }
                        }
                    }
                    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                        PlaylistCover(
                            playlist,
                            Modifier.size(230.dp).shadow(24.dp, clip = false),
                            corner = 4.dp
                        )
                    }
                    Spacer(Modifier.height(20.dp))
                    Text(
                        playlist.name, style = MaterialTheme.typography.headlineMedium,
                        modifier = Modifier.padding(horizontal = 16.dp), maxLines = 2
                    )
                    if (playlist.subtitle != null) Text(
                        playlist.subtitle, style = MaterialTheme.typography.bodyMedium, color = Color.White.copy(alpha = 0.8f),
                        modifier = Modifier.padding(horizontal = 16.dp, vertical = 2.dp)
                    )
                    Spacer(Modifier.height(6.dp))
                    Text(
                        if (playlist.tracks.isEmpty()) "No songs"
                        else "${songCount(playlist.playable.size)} • ${formatTotal(playlist.totalMs)}" +
                                if (playlist.hiddenCount > 0) " • ${playlist.hiddenCount} hidden" else "",
                        style = MaterialTheme.typography.bodyMedium, color = TextSecondary,
                        modifier = Modifier.padding(horizontal = 16.dp)
                    )
                    Row(
                        Modifier.fillMaxWidth().padding(start = 8.dp, end = 16.dp, top = 4.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        IconButton(onClick = onShuffle) {
                            Icon(
                                Icons.Rounded.Shuffle, "Shuffle",
                                tint = if (shuffle) Accent else TextSecondary, modifier = Modifier.size(28.dp)
                            )
                        }
                        Box {
                            TextButton(onClick = { sortOpen = true }) {
                                Icon(Icons.AutoMirrored.Rounded.Sort, null, tint = TextSecondary, modifier = Modifier.size(20.dp))
                                Spacer(Modifier.size(6.dp))
                                Text(playlist.sort.label, color = TextSecondary, style = MaterialTheme.typography.bodySmall)
                            }
                            DropdownMenu(expanded = sortOpen, onDismissRequest = { sortOpen = false }, containerColor = Surface2) {
                                SortMode.entries.forEach { m ->
                                    DropdownMenuItem(
                                        text = { Text(m.label, color = if (m == playlist.sort) Accent else Color.White) },
                                        onClick = { sortOpen = false; onSort(m) },
                                    )
                                }
                            }
                        }
                        Spacer(Modifier.weight(1f))
                        val playing = isPlayingThis && player.playWhenReady
                        FilledIconButton(
                            onClick = {
                                if (isPlayingThis) onTogglePlay() else onPlayAll(shuffle)
                            },
                            enabled = playlist.playable.isNotEmpty() || isPlayingThis,
                            modifier = Modifier.size(58.dp),
                            shape = CircleShape,
                            colors = IconButtonDefaults.filledIconButtonColors(
                                containerColor = Accent, contentColor = Color.Black
                            )
                        ) {
                            Icon(
                                if (playing) Icons.Rounded.Pause else Icons.Rounded.PlayArrow,
                                if (playing) "Pause" else "Play", modifier = Modifier.size(34.dp)
                            )
                        }
                    }
                }
            }
        }
        if (playlist.rows.isEmpty()) {
            item {
                Text(
                    if (playlist.tracks.isNotEmpty()) "Every song here is hidden.\nTurn on \u201cShow hidden songs\u201d in Settings to see them."
                    else if (playlist.id == LIKED_ID) "Songs you like will appear here.\nTap the heart in the player."
                    else if (playlist.kind == ViewKind.User) "This playlist is empty.\nAdd songs with \u201cAdd to playlist\u2026\u201d in a song's \u201c\u2026\u201d menu."
                    else "This playlist is empty.",
                    color = TextSecondary, textAlign = TextAlign.Center,
                    modifier = Modifier.fillMaxWidth().padding(32.dp)
                )
            }
        }
        if (canReorder) {
            itemsIndexed(rows, key = { _, t -> t.path }, contentType = { _, _ -> REORDERABLE }) { _, t ->
                Row(
                    Modifier.fillMaxWidth().draggedRow(reorder, t.path).background(MaterialTheme.colorScheme.background),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    TrackRow(
                        track = t,
                        isCurrent = t.path == player.currentPath,
                        isPlaying = player.isPlaying,
                        liked = t.path in liked,
                        onClick = { onPlay(playlist.rows.indexOf(t).coerceAtLeast(0)) },
                        hidden = t.path in playlist.hidden,
                        onMore = { onMore(t) },
                        modifier = Modifier.weight(1f),
                    )
                    DragHandle(reorder, t.path)
                }
            }
        } else itemsIndexed(playlist.rows, key = { _, t -> t.path }) { i, t ->
            TrackRow(
                track = t,
                isCurrent = t.path == player.currentPath,
                isPlaying = player.isPlaying,
                liked = t.path in liked,
                onClick = { onPlay(i) },
                hidden = t.path in playlist.hidden,
                onMore = { onMore(t) },
            )
        }
    }

    if (renaming && onRename != null) NameDialog(
        title = "Rename playlist", initial = playlist.name, confirm = "Save",
        onDismiss = { renaming = false }, onConfirm = { renaming = false; onRename(it) },
    )
    if (deleting && onDelete != null) AlertDialog(
        onDismissRequest = { deleting = false },
        containerColor = Surface1,
        title = { Text("Delete \u201c${playlist.name}\u201d?") },
        text = { Text("The playlist goes away; its songs stay on the phone.") },
        confirmButton = { TextButton(onClick = { deleting = false; onDelete() }) { Text("Delete", color = Color(0xFFF15E6C)) } },
        dismissButton = { TextButton(onClick = { deleting = false }) { Text("Cancel", color = Color.White) } },
    )
}
