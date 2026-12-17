package com.mediadrop.music.ui.components

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.PlaylistAdd
import androidx.compose.material.icons.automirrored.rounded.PlaylistPlay
import androidx.compose.material.icons.automirrored.rounded.QueueMusic
import androidx.compose.material.icons.rounded.Album
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.Person
import androidx.compose.material.icons.rounded.RemoveCircleOutline
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.rounded.Favorite
import androidx.compose.material.icons.rounded.FavoriteBorder
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import android.os.Build
import android.view.View
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.window.DialogWindowProvider
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mediadrop.music.data.Track
import com.mediadrop.music.ui.theme.Accent
import com.mediadrop.music.ui.theme.Surface1
import com.mediadrop.music.ui.theme.TextSecondary
import kotlinx.coroutines.launch

private val DeleteRed = Color(0xFFF15E6C)

/** The "..." menu of a song, as a bottom sheet. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TrackMenu(
    track: Track,
    liked: Boolean,
    hidden: Boolean,
    onDismiss: () -> Unit,
    onLike: () -> Unit,
    onPlayNext: () -> Unit,
    onAddToQueue: () -> Unit,
    onHide: (Boolean) -> Unit,
    onDelete: () -> Unit,
    onAddToPlaylist: () -> Unit,
    /** Set when the menu was opened from a playlist made in the app. */
    onRemoveFromPlaylist: (() -> Unit)? = null,
    onGoToArtist: (() -> Unit)? = null,
    onGoToAlbum: (() -> Unit)? = null,
) {
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    // Close the sheet with its animation, then run the action.
    fun act(block: () -> Unit) {
        scope.launch { sheet.hide() }.invokeOnCompletion {
            onDismiss()
            block()
        }
    }
    ModalBottomSheet(
        onDismissRequest = onDismiss, sheetState = sheet, containerColor = Surface1,
        // The sheet runs to the bottom edge; its content stays above the navigation bar.
        contentWindowInsets = { WindowInsets(0) },
    ) {
        SheetEdgeToEdge()
        Column(Modifier.fillMaxWidth().navigationBarsPadding().padding(bottom = 8.dp).verticalScroll(rememberScrollState())) {
            Row(
                Modifier.padding(horizontal = 16.dp).padding(bottom = 12.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                CoverImage(track.coverKey, Modifier.size(52.dp), corner = 4.dp, seed = track.path)
                Spacer(Modifier.width(12.dp))
                Column(Modifier.weight(1f)) {
                    Text(
                        track.title, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Bold,
                        maxLines = 1, overflow = TextOverflow.Ellipsis
                    )
                    Text(
                        track.artist, style = MaterialTheme.typography.bodyMedium, color = TextSecondary,
                        maxLines = 1, overflow = TextOverflow.Ellipsis
                    )
                }
            }
            HorizontalDivider(color = Color.White.copy(alpha = 0.1f))
            MenuItem(
                if (liked) Icons.Rounded.Favorite else Icons.Rounded.FavoriteBorder,
                if (liked) "Remove from Liked Songs" else "Add to Liked Songs",
                tint = if (liked) Accent else Color.White,
            ) { act(onLike) }
            MenuItem(Icons.AutoMirrored.Rounded.PlaylistPlay, "Play next") { act(onPlayNext) }
            MenuItem(Icons.AutoMirrored.Rounded.QueueMusic, "Add to queue") { act(onAddToQueue) }
            MenuItem(Icons.AutoMirrored.Rounded.PlaylistAdd, "Add to playlist…") { act(onAddToPlaylist) }
            if (onRemoveFromPlaylist != null) {
                MenuItem(Icons.Rounded.RemoveCircleOutline, "Remove from this playlist") { act(onRemoveFromPlaylist) }
            }
            if (onGoToArtist != null) MenuItem(Icons.Rounded.Person, "Go to artist") { act(onGoToArtist) }
            if (onGoToAlbum != null) MenuItem(Icons.Rounded.Album, "Go to album") { act(onGoToAlbum) }
            MenuItem(
                if (hidden) Icons.Rounded.Visibility else Icons.Rounded.VisibilityOff,
                if (hidden) "Show song" else "Hide song",
                subtitle = if (hidden) "Play and shuffle will pick it again" else "Play and shuffle will skip it",
            ) { act { onHide(!hidden) } }
            MenuItem(Icons.Rounded.Delete, "Delete from phone", tint = DeleteRed, color = DeleteRed) {
                act(onDelete)
            }
        }
    }
}

/**
 * 3-button navigation: the system draws a dark scrim behind the buttons of a sheet's window;
 * turn it off so the sheet colour runs to the bottom edge.
 */
@Composable
fun SheetEdgeToEdge() {
    val view = LocalView.current
    SideEffect {
        if (Build.VERSION.SDK_INT >= 29) {
            var v: Any? = view
            while (v != null && v !is DialogWindowProvider) v = (v as? View)?.parent
            (v as? DialogWindowProvider)?.window?.isNavigationBarContrastEnforced = false
        }
    }
}

@Composable
private fun MenuItem(
    icon: ImageVector,
    label: String,
    tint: Color = Color.White,
    color: Color = Color.White,
    subtitle: String? = null,
    onClick: () -> Unit,
) {
    Row(
        Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 20.dp, vertical = 14.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Icon(icon, null, tint = tint, modifier = Modifier.size(24.dp))
        Spacer(Modifier.width(16.dp))
        Column {
            Text(label, style = MaterialTheme.typography.bodyLarge, color = color)
            if (subtitle != null) {
                Text(subtitle, style = MaterialTheme.typography.bodySmall, color = TextSecondary)
            }
        }
    }
}
