package com.mediadrop.music.ui.screens

import android.app.Activity
import android.view.WindowManager
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.mediadrop.music.data.Library
import com.mediadrop.music.data.StatsData
import com.mediadrop.music.data.Track
import com.mediadrop.music.data.splitArtists
import com.mediadrop.music.data.Stats
import com.mediadrop.music.sync.SyncServer
import com.mediadrop.music.ui.components.CoverImage
import com.mediadrop.music.ui.theme.Green
import com.mediadrop.music.ui.theme.Surface2
import com.mediadrop.music.ui.theme.TextSecondary
import java.text.DateFormatSymbols
import java.util.Calendar

private fun hours(ms: Long): String {
    val min = ms / 60_000
    return when {
        min < 60 -> "$min min"
        min < 600 -> "%d h %02d".format(min / 60, min % 60)
        else -> "${min / 60} h"
    }
}

@Composable
private fun TopBar(title: String, onBack: () -> Unit) {
    Row(Modifier.statusBarsPadding().padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
        IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Rounded.ArrowBack, "Back") }
        Text(title, style = MaterialTheme.typography.headlineSmall)
    }
}

@Composable
private fun Card(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    Box(modifier.clip(RoundedCornerShape(10.dp)).background(Surface2).padding(14.dp)) { content() }
}

/** Listening time per month and overall, most played songs and artists. */
@Composable
fun StatsScreen(
    stats: StatsData,
    library: Library,
    onPlay: (Track) -> Unit,
    onBack: () -> Unit,
    contentPadding: PaddingValues,
) {
    fun track(key: String): Track? = library.byKey[key]?.firstOrNull()?.let { library.tracks[it] }
    val total = stats.months.values.sum()
    val thisMonth = stats.months[Stats.monthKey(System.currentTimeMillis())] ?: 0L
    val topSongs = stats.songs.entries.filter { it.value.plays > 0 }
        .sortedByDescending { it.value.plays }.mapNotNull { e -> track(e.key)?.let { it to e.value.plays } }.take(25)
    val artistPlays = HashMap<String, Pair<String, Int>>()
    stats.songs.forEach { (key, s) ->
        val t = track(key) ?: return@forEach
        splitArtists(t.artist).forEach { a ->
            val k = a.lowercase()
            val cur = artistPlays[k]
            artistPlays[k] = (cur?.first ?: a) to ((cur?.second ?: 0) + s.plays)
        }
    }
    val topArtists = artistPlays.values.filter { it.second > 0 }.sortedByDescending { it.second }.take(10)

    // The last 12 months, oldest first.
    val months = (11 downTo 0).map { back ->
        val c = Calendar.getInstance().apply { add(Calendar.MONTH, -back) }
        val key = Stats.monthKey(c.timeInMillis)
        DateFormatSymbols.getInstance().shortMonths[c.get(Calendar.MONTH)].take(3) to (stats.months[key] ?: 0L)
    }
    val maxMonth = months.maxOf { it.second }.coerceAtLeast(1)

    LazyColumn(Modifier.fillMaxSize(), contentPadding = contentPadding) {
        item { TopBar("Listening stats", onBack) }
        item {
            Row(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Card(Modifier.weight(1f)) {
                    Column {
                        Text("This month", color = TextSecondary, style = MaterialTheme.typography.bodySmall)
                        Text(hours(thisMonth), style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold)
                    }
                }
                Card(Modifier.weight(1f)) {
                    Column {
                        Text("All time", color = TextSecondary, style = MaterialTheme.typography.bodySmall)
                        Text(hours(total), style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold)
                    }
                }
            }
        }
        item {
            Card(Modifier.padding(16.dp).fillMaxWidth()) {
                Column {
                    Text("Listening time per month", style = MaterialTheme.typography.titleSmall)
                    Spacer(Modifier.height(12.dp))
                    Row(Modifier.fillMaxWidth().height(120.dp), verticalAlignment = Alignment.Bottom) {
                        months.forEach { (_, ms) ->
                            Box(Modifier.weight(1f).fillMaxHeight().padding(horizontal = 3.dp), contentAlignment = Alignment.BottomCenter) {
                                Box(
                                    Modifier.fillMaxWidth().fillMaxHeight((ms.toFloat() / maxMonth).coerceAtLeast(0.02f))
                                        .clip(RoundedCornerShape(topStart = 3.dp, topEnd = 3.dp))
                                        .background(if (ms > 0) Green else Color.White.copy(alpha = 0.15f))
                                )
                            }
                        }
                    }
                    Row(Modifier.fillMaxWidth().padding(top = 4.dp)) {
                        months.forEach { (name, _) ->
                            Text(
                                name.take(1).uppercase(), modifier = Modifier.weight(1f), textAlign = TextAlign.Center,
                                color = TextSecondary, fontSize = 11.sp,
                            )
                        }
                    }
                }
            }
        }
        if (topSongs.isEmpty()) item {
            Text(
                "Play some music: your most played songs and artists show up here. " +
                        "A song counts once you have listened to 30 seconds of it.",
                color = TextSecondary, textAlign = TextAlign.Center,
                modifier = Modifier.fillMaxWidth().padding(24.dp),
            )
        }
        if (topArtists.isNotEmpty()) {
            item { SectionTitle("Top artists") }
            itemsIndexed(topArtists) { i, (name, plays) ->
                Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("${i + 1}", color = TextSecondary, modifier = Modifier.width(28.dp))
                    Text(name, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text("$plays plays", color = TextSecondary, style = MaterialTheme.typography.bodySmall)
                }
            }
        }
        if (topSongs.isNotEmpty()) {
            item { SectionTitle("Most played songs") }
            itemsIndexed(topSongs) { i, (t, plays) ->
                Row(
                    Modifier.fillMaxWidth().clickable { onPlay(t) }.padding(horizontal = 16.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text("${i + 1}", color = TextSecondary, modifier = Modifier.width(28.dp))
                    CoverImage(t.coverKey, Modifier.size(44.dp), corner = 4.dp, seed = t.path)
                    Spacer(Modifier.width(12.dp))
                    Column(Modifier.weight(1f)) {
                        Text(t.title, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(t.artist, color = TextSecondary, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    Text("$plays", color = TextSecondary, style = MaterialTheme.typography.bodySmall)
                }
            }
        }
        item { Spacer(Modifier.height(16.dp)) }
    }
}

/** Wi-Fi sync: the phone listens while this screen is open; the PC runs sync-wifi.cmd. */
@Composable
fun WifiSyncScreen(
    status: SyncServer.Status,
    onStart: () -> Unit,
    onStop: () -> Unit,
    onBack: () -> Unit,
    contentPadding: PaddingValues,
) {
    val context = LocalContext.current
    DisposableEffect(Unit) {
        onStart()
        // The phone must stay awake while the PC talks to it.
        val window = (context as? Activity)?.window
        window?.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        onDispose {
            window?.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            onStop()
        }
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = contentPadding) {
        item { TopBar("Sync with PC", onBack) }
        item {
            Column(Modifier.fillMaxWidth().padding(16.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Box(
                    Modifier.size(84.dp).clip(RoundedCornerShape(42.dp)).background(Green),
                    contentAlignment = Alignment.Center,
                ) {
                    if (status.busy) CircularProgressIndicator(color = Color.Black, strokeWidth = 3.dp, modifier = Modifier.size(44.dp))
                    else Icon(Icons.Rounded.Wifi, null, tint = Color.Black, modifier = Modifier.size(44.dp))
                }
                Spacer(Modifier.height(16.dp))
                if (!status.running) Text("Starting…", color = TextSecondary)
                else {
                    Text("Code", color = TextSecondary, style = MaterialTheme.typography.bodySmall)
                    Text(
                        status.code.chunked(3).joinToString(" "), fontFamily = FontFamily.Monospace,
                        style = MaterialTheme.typography.displaySmall, fontWeight = FontWeight.Bold,
                    )
                    Spacer(Modifier.height(8.dp))
                    Text(
                        status.address?.let { "Phone address: $it" } ?: "Not on Wi-Fi: connect the phone to the same network as the PC",
                        color = if (status.address == null) Color(0xFFFFB74D) else TextSecondary,
                        textAlign = TextAlign.Center,
                    )
                }
            }
        }
        item {
            Card(Modifier.padding(16.dp).fillMaxWidth()) {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("On the PC", style = MaterialTheme.typography.titleSmall)
                    Text(
                        "Run sync-wifi.cmd in the MediaDrop folder and type this code. Keep this screen open until it says it is done.\n\n" +
                                "• Songs only on the PC are sent to the phone.\n" +
                                "• Songs downloaded on the phone are copied to the PC.\n" +
                                "• Songs deleted in the app are removed from the PC library (moved to a “-removed” folder).",
                        color = TextSecondary, style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
        }
        item { SectionTitle("Activity") }
        items(status.log.asReversed()) { line ->
            Text(line, style = MaterialTheme.typography.bodySmall, color = TextSecondary, modifier = Modifier.padding(horizontal = 16.dp, vertical = 2.dp))
        }
        item { Spacer(Modifier.height(16.dp)) }
    }
}
