package com.mediadrop.music.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Favorite
import androidx.compose.material.icons.rounded.LibraryMusic
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mediadrop.music.data.ALL_SONGS_ID
import com.mediadrop.music.data.LIKED_ID
import com.mediadrop.music.data.MOST_PLAYED_ID
import com.mediadrop.music.data.RECENT_ADDED_ID
import androidx.compose.material.icons.rounded.Schedule
import androidx.compose.material.icons.rounded.BarChart
import com.mediadrop.music.ui.PlaylistView
import com.mediadrop.music.ui.components.songCount
import com.mediadrop.music.ui.components.MosaicCover
import com.mediadrop.music.ui.theme.Surface2
import com.mediadrop.music.ui.theme.TextSecondary
import java.util.Calendar

private fun greeting(): String = when (Calendar.getInstance().get(Calendar.HOUR_OF_DAY)) {
    in 5..11 -> "Good morning"
    in 12..17 -> "Good afternoon"
    else -> "Good evening"
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HomeScreen(
    playlists: List<PlaylistView>,
    recent: List<String>,
    scanning: Boolean,
    playingFrom: String?,
    onRefresh: () -> Unit,
    onOpen: (PlaylistView) -> Unit,
    onSettings: () -> Unit,
    onDownload: () -> Unit,
    contentPadding: PaddingValues,
) {
    val liked = playlists.firstOrNull { it.id == LIKED_ID }
    val all = playlists.firstOrNull { it.id == ALL_SONGS_ID }
    val added = playlists.firstOrNull { it.id == RECENT_ADDED_ID }
    val most = playlists.firstOrNull { it.id == MOST_PLAYED_ID }?.takeIf { it.tracks.isNotEmpty() }
    val folders = playlists.filter { !it.virtual }
    val recentViews = recent.mapNotNull { id -> playlists.firstOrNull { it.id == id } }

    PullToRefreshBox(isRefreshing = scanning, onRefresh = onRefresh, modifier = Modifier.fillMaxSize()) {
        LazyColumn(
            Modifier.fillMaxSize().background(
                Brush.verticalGradient(0f to Color(0xFF1F3A2A), 0.35f to MaterialTheme.colorScheme.background)
            ),
            contentPadding = contentPadding,
        ) {
            item {
                Row(
                    Modifier.statusBarsPadding().padding(start = 16.dp, end = 4.dp, top = 12.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(greeting(), style = MaterialTheme.typography.headlineMedium, modifier = Modifier.weight(1f))
                    IconButton(onClick = onDownload) { Icon(Icons.Rounded.Download, "Download a song") }
                    IconButton(onClick = onRefresh) { Icon(Icons.Rounded.Refresh, "Rescan") }
                    IconButton(onClick = onSettings) { Icon(Icons.Rounded.Settings, "Settings") }
                }
            }
            item {
                Row(
                    Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    if (liked != null) QuickTile(
                        liked, Icons.Rounded.Favorite,
                        listOf(Color(0xFF4B2BD1), Color(0xFF9FC9C0)), playingFrom == liked.id,
                        Modifier.weight(1f)
                    ) { onOpen(liked) }
                    if (all != null) QuickTile(
                        all, Icons.Rounded.LibraryMusic,
                        listOf(Color(0xFF0E8A43), Color(0xFF1ED760)), playingFrom == all.id,
                        Modifier.weight(1f)
                    ) { onOpen(all) }
                }
            }
            if (added != null && added.tracks.isNotEmpty()) item {
                Row(
                    Modifier.padding(horizontal = 16.dp).padding(bottom = 4.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    QuickTile(
                        added, Icons.Rounded.Schedule, RECENT_COLORS, playingFrom == added.id, Modifier.weight(1f)
                    ) { onOpen(added) }
                    if (most != null) QuickTile(
                        most, Icons.Rounded.BarChart, MOST_COLORS, playingFrom == most.id, Modifier.weight(1f)
                    ) { onOpen(most) }
                    else Spacer(Modifier.weight(1f))
                }
            }
            if (recentViews.isNotEmpty()) {
                item { SectionTitle("Recently played") }
                item {
                    LazyRow(
                        contentPadding = PaddingValues(horizontal = 16.dp),
                        horizontalArrangement = Arrangement.spacedBy(14.dp)
                    ) {
                        items(recentViews, key = { it.id }) { p ->
                            Column(Modifier.width(130.dp).clickable { onOpen(p) }) {
                                PlaylistCover(p, Modifier.size(130.dp))
                                Spacer(Modifier.height(8.dp))
                                Text(
                                    p.name, style = MaterialTheme.typography.bodyMedium,
                                    fontWeight = FontWeight.SemiBold, maxLines = 2, overflow = TextOverflow.Ellipsis
                                )
                            }
                        }
                    }
                }
            }
            if (folders.isNotEmpty()) {
                item { SectionTitle("Your playlists") }
                items(folders.chunked(2)) { pair ->
                    Row(
                        Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                        horizontalArrangement = Arrangement.spacedBy(14.dp)
                    ) {
                        pair.forEach { p ->
                            Column(Modifier.weight(1f).clickable { onOpen(p) }) {
                                PlaylistCover(p, Modifier.fillMaxWidth().aspectRatio(1f))
                                Spacer(Modifier.height(8.dp))
                                Text(
                                    p.name, style = MaterialTheme.typography.titleSmall,
                                    color = if (playingFrom == p.id) MaterialTheme.colorScheme.primary else Color.White,
                                    maxLines = 1, overflow = TextOverflow.Ellipsis
                                )
                                Text(
                                    songCount(p.playable.size), style = MaterialTheme.typography.bodySmall,
                                    color = TextSecondary
                                )
                            }
                        }
                        if (pair.size == 1) Spacer(Modifier.weight(1f))
                    }
                }
            }
            item { Spacer(Modifier.height(16.dp)) }
        }
    }
}

private val RECENT_COLORS = listOf(Color(0xFF1E6FD9), Color(0xFF7FB4F5))
private val MOST_COLORS = listOf(Color(0xFFD9541E), Color(0xFFF5B27F))

@Composable
fun SectionTitle(text: String) {
    Text(
        text, style = MaterialTheme.typography.titleLarge,
        modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 20.dp, bottom = 10.dp)
    )
}

@Composable
fun PlaylistCover(p: PlaylistView, modifier: Modifier, corner: androidx.compose.ui.unit.Dp = 6.dp) {
    when (p.id) {
        LIKED_ID -> GradientIcon(Icons.Rounded.Favorite, listOf(Color(0xFF4B2BD1), Color(0xFF9FC9C0)), modifier, corner)
        ALL_SONGS_ID -> GradientIcon(Icons.Rounded.LibraryMusic, listOf(Color(0xFF0E8A43), Color(0xFF1ED760)), modifier, corner)
        RECENT_ADDED_ID -> GradientIcon(Icons.Rounded.Schedule, RECENT_COLORS, modifier, corner)
        MOST_PLAYED_ID -> GradientIcon(Icons.Rounded.BarChart, MOST_COLORS, modifier, corner)
        else -> MosaicCover(p.coverKeys, modifier, corner, seed = p.id)
    }
}

@Composable
fun GradientIcon(icon: ImageVector, colors: List<Color>, modifier: Modifier, corner: androidx.compose.ui.unit.Dp) {
    Box(
        modifier.clip(RoundedCornerShape(corner)).background(Brush.linearGradient(colors)),
        contentAlignment = Alignment.Center
    ) {
        Icon(icon, null, tint = Color.White, modifier = Modifier.fillMaxSize(0.42f))
    }
}

@Composable
private fun QuickTile(
    p: PlaylistView,
    icon: ImageVector,
    colors: List<Color>,
    active: Boolean,
    modifier: Modifier,
    onClick: () -> Unit,
) {
    Row(
        modifier.height(60.dp).clip(RoundedCornerShape(6.dp)).background(Surface2).clickable(onClick = onClick),
        verticalAlignment = Alignment.CenterVertically
    ) {
        GradientIcon(icon, colors, Modifier.size(60.dp), 0.dp)
        Column(Modifier.padding(horizontal = 10.dp)) {
            Text(
                p.name, style = MaterialTheme.typography.titleSmall, maxLines = 1,
                color = if (active) MaterialTheme.colorScheme.primary else Color.White
            )
            Text(songCount(p.playable.size), style = MaterialTheme.typography.bodySmall, color = TextSecondary)
        }
    }
}
