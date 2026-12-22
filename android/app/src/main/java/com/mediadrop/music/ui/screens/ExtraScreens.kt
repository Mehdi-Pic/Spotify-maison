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
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.TextButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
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
import com.mediadrop.music.data.StatsData
import com.mediadrop.music.data.Track
import com.mediadrop.music.data.Stats
import com.mediadrop.music.sync.SyncServer
import com.mediadrop.music.sync.TagFixer
import com.mediadrop.music.ui.WrappedState
import com.mediadrop.music.ui.components.CoverImage
import com.mediadrop.music.ui.theme.Accent
import com.mediadrop.music.ui.theme.Surface2
import com.mediadrop.music.ui.theme.TextSecondary
import java.text.DateFormatSymbols
import java.time.DayOfWeek
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.TextStyle
import java.util.Calendar
import java.util.Locale

private fun hours(ms: Long): String {
    val min = ms / 60_000
    return when {
        ms in 1 until 60_000 -> "${ms / 1000} s"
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

/** "1 play", "3 plays". */
private fun n(count: Int, word: String) = "$count $word" + if (count == 1) "" else "s"

private val DAY_PARTS = listOf("at night", "in the morning", "in the afternoon", "in the evening")

/** One figure with its caption, as a tile. */
@Composable
private fun Fact(value: String, label: String, modifier: Modifier = Modifier) {
    Card(modifier) {
        Column {
            Text(value, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold, maxLines = 1)
            Text(label, color = TextSecondary, style = MaterialTheme.typography.bodySmall, maxLines = 2)
        }
    }
}

/** Bars of the same width, the tallest value filling the height. */
@Composable
private fun Bars(values: List<Long>, labels: List<String>, height: Int = 90) {
    val max = (values.maxOrNull() ?: 0L).coerceAtLeast(1)
    Row(Modifier.fillMaxWidth().height(height.dp), verticalAlignment = Alignment.Bottom) {
        values.forEach { v ->
            Box(Modifier.weight(1f).fillMaxHeight().padding(horizontal = 1.5.dp), contentAlignment = Alignment.BottomCenter) {
                Box(
                    Modifier.fillMaxWidth().fillMaxHeight((v.toFloat() / max).coerceAtLeast(0.02f))
                        .clip(RoundedCornerShape(topStart = 3.dp, topEnd = 3.dp))
                        .background(if (v > 0) Accent else Color.White.copy(alpha = 0.15f))
                )
            }
        }
    }
    Row(Modifier.fillMaxWidth().padding(top = 4.dp)) {
        labels.forEach { l ->
            Text(l, modifier = Modifier.weight(1f), textAlign = TextAlign.Center, color = TextSecondary, fontSize = 11.sp, maxLines = 1, softWrap = false, overflow = TextOverflow.Visible)
        }
    }
}

@Composable
private fun RankRow(rank: Int, title: String, subtitle: String?, value: String, onClick: (() -> Unit)?, cover: (@Composable () -> Unit)? = null) {
    Row(
        Modifier.fillMaxWidth().then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier)
            .padding(horizontal = 16.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text("$rank", color = TextSecondary, modifier = Modifier.width(28.dp))
        if (cover != null) {
            cover()
            Spacer(Modifier.width(12.dp))
        }
        Column(Modifier.weight(1f)) {
            Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (subtitle != null) Text(subtitle, color = TextSecondary, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Spacer(Modifier.width(8.dp))
        Text(value, color = TextSecondary, style = MaterialTheme.typography.bodySmall)
    }
}

/**
 * Listening stats: the totals, then the recap of a period (a year, the last weeks, all time)
 * computed from the dated listening history.
 */
@Composable
fun StatsScreen(
    stats: StatsData,
    state: WrappedState?,
    onPeriod: (String) -> Unit,
    onPlay: (Track) -> Unit,
    onArtist: (String) -> Unit,
    onBack: () -> Unit,
    contentPadding: PaddingValues,
) {
    val total = stats.months.values.sum()
    val thisMonth = stats.months[Stats.monthKey(System.currentTimeMillis())] ?: 0L
    // The last 12 months, oldest first.
    val months = (11 downTo 0).map { back ->
        val c = Calendar.getInstance().apply { add(Calendar.MONTH, -back) }
        val key = Stats.monthKey(c.timeInMillis)
        DateFormatSymbols.getInstance().shortMonths[c.get(Calendar.MONTH)].take(1).uppercase() to (stats.months[key] ?: 0L)
    }
    val w = state?.wrapped
    val day = remember(w?.period) {
        DateTimeFormatter.ofPattern(if (w?.period?.allTime == true) "d MMM yyyy" else "d MMM")
    }
    var allSongs by remember(w?.period?.id) { mutableStateOf(false) }

    LazyColumn(Modifier.fillMaxSize(), contentPadding = contentPadding) {
        item { TopBar("Listening stats", onBack) }
        item {
            Row(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Fact(hours(thisMonth), "This month", Modifier.weight(1f))
                Fact(hours(total), "All time", Modifier.weight(1f))
            }
        }
        item {
            Card(Modifier.padding(16.dp).fillMaxWidth()) {
                Column {
                    Text("Listening time per month", style = MaterialTheme.typography.titleSmall)
                    Spacer(Modifier.height(12.dp))
                    Bars(months.map { it.second }, months.map { it.first }, height = 120)
                }
            }
        }
        if (state == null || w == null) return@LazyColumn

        item { SectionTitle("Your recap") }
        item {
            LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                items(state.periods, key = { it.id }) { p ->
                    val on = p.id == w.period.id
                    Text(
                        p.label, color = if (on) Color.Black else Color.White, style = MaterialTheme.typography.bodyMedium,
                        modifier = Modifier.clip(RoundedCornerShape(20.dp)).background(if (on) Accent else Surface2)
                            .clickable { onPeriod(p.id) }.padding(horizontal = 14.dp, vertical = 8.dp),
                    )
                }
            }
        }
        if (w.empty) {
            item {
                Text(
                    "Nothing listened in this period yet. A song counts once you have listened to 30 seconds of it.",
                    color = TextSecondary, textAlign = TextAlign.Center,
                    modifier = Modifier.fillMaxWidth().padding(24.dp),
                )
            }
            return@LazyColumn
        }

        item {
            Card(Modifier.padding(16.dp).fillMaxWidth()) {
                Column {
                    Text("Minutes listened", color = TextSecondary, style = MaterialTheme.typography.bodySmall)
                    Text("%,d".format(w.totalMs / 60_000), style = MaterialTheme.typography.displayMedium, fontWeight = FontWeight.Bold, color = Accent)
                    Text(
                        "${hours(w.totalMs)} · ${n(w.plays, "play")} · ${n(w.songs, "song")} · ${n(w.artists, "artist")}",
                        color = TextSecondary, style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
        }
        if (w.activeDays > 0) {
            item {
                Row(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Fact("${w.activeDays}", "${if (w.activeDays == 1) "day" else "days"} with music · ${hours(w.totalMs / w.activeDays)} a day", Modifier.weight(1f))
                    Fact("${w.streak}", "${if (w.streak == 1) "day" else "days"} in a row, longest streak", Modifier.weight(1f))
                }
            }
            item {
                Row(Modifier.padding(horizontal = 16.dp, vertical = 10.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Fact(w.bestDay?.format(day) ?: "–", "biggest day · ${hours(w.bestDayMs)}", Modifier.weight(1f))
                    if (w.discoveries != null) Fact("${w.discoveries}", "${if (w.discoveries == 1) "song" else "songs"} played for the first time", Modifier.weight(1f))
                    else Fact("${w.albums}", if (w.albums == 1) "album" else "albums", Modifier.weight(1f))
                }
            }
        }

        w.topSongs.firstOrNull()?.let { s ->
            item { SectionTitle("Top song") }
            item {
                Card(Modifier.padding(horizontal = 16.dp).fillMaxWidth().then(if (s.track != null) Modifier.clickable { onPlay(s.track) } else Modifier)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        CoverImage(s.track?.coverKey, Modifier.size(84.dp), corner = 6.dp, seed = s.track?.path ?: s.key)
                        Spacer(Modifier.width(14.dp))
                        Column {
                            Text(s.title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            Text(s.artist, color = TextSecondary, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Spacer(Modifier.height(6.dp))
                            Text("${n(s.plays, "play")} · ${hours(s.ms)}", style = MaterialTheme.typography.bodySmall)
                            val facts = listOfNotNull(
                                s.firstDay?.let { "first played ${it.format(day)}" },
                                s.peakDay?.takeIf { s.peakPlays > 1 }?.let { "${s.peakPlays} times on ${it.format(day)}" },
                            )
                            if (facts.isNotEmpty()) Text(facts.joinToString(" · "), color = TextSecondary, style = MaterialTheme.typography.bodySmall)
                        }
                    }
                }
            }
        }

        if (w.topArtists.isNotEmpty()) {
            item { SectionTitle("Top artists") }
            itemsIndexed(w.topArtists.take(10)) { i, a ->
                RankRow(i + 1, a.name, "${n(a.plays, "play")} · ${n(a.songs, "song")}", hours(a.ms), onClick = { onArtist(a.name) })
            }
            if (w.topArtists.size >= 5) item {
                Text(
                    "Your five top artists make ${(w.top5Share * 100).toInt()} % of your listening time.",
                    color = TextSecondary, style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
                )
            }
        }

        if (w.topSongs.isNotEmpty()) {
            item { SectionTitle("Top songs") }
            val shown = if (allSongs) w.topSongs else w.topSongs.take(10)
            itemsIndexed(shown, key = { _, s -> s.key }) { i, s ->
                RankRow(
                    i + 1, s.title, s.artist, "${s.plays}",
                    onClick = s.track?.let { t -> { onPlay(t) } },
                ) { CoverImage(s.track?.coverKey, Modifier.size(44.dp), corner = 4.dp, seed = s.track?.path ?: s.key) }
            }
            if (!allSongs && w.topSongs.size > 10) item {
                Text(
                    "Show the top ${w.topSongs.size}", color = Accent, style = MaterialTheme.typography.bodyMedium,
                    modifier = Modifier.clickable { allSongs = true }.padding(horizontal = 16.dp, vertical = 10.dp),
                )
            }
        }

        if (w.topAlbums.isNotEmpty()) {
            item { SectionTitle("Top albums") }
            itemsIndexed(w.topAlbums.take(5)) { i, a ->
                RankRow(i + 1, a.name, a.artist, hours(a.ms), onClick = null) {
                    CoverImage(a.track?.coverKey, Modifier.size(44.dp), corner = 4.dp, seed = a.track?.path ?: a.name)
                }
            }
        }

        if (w.activeDays > 0) {
            item { SectionTitle("When you listen") }
            item {
                Card(Modifier.padding(horizontal = 16.dp).fillMaxWidth()) {
                    Column {
                        Text(
                            w.dayPart?.let { "Mostly ${DAY_PARTS[it]}" } ?: "By hour of the day",
                            style = MaterialTheme.typography.titleSmall,
                        )
                        Spacer(Modifier.height(12.dp))
                        Bars(w.hours, List(24) { if (it % 6 == 0) "${it}h" else "" })
                        Spacer(Modifier.height(18.dp))
                        Text("By day of the week", style = MaterialTheme.typography.titleSmall)
                        Spacer(Modifier.height(12.dp))
                        Bars(w.weekdays, DayOfWeek.entries.map { it.getDisplayName(TextStyle.SHORT, Locale.getDefault()) }, height = 70)
                    }
                }
            }
        }

        if (w.months.size > 1) {
            item { SectionTitle("Month by month") }
            items(w.months, key = { it.month.toString() }) { m ->
                Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        m.month.month.getDisplayName(TextStyle.SHORT, Locale.getDefault()) +
                                if (w.period.allTime) " ${m.month.year % 100}" else "",
                        color = TextSecondary, modifier = Modifier.width(64.dp), maxLines = 1,
                    )
                    Column(Modifier.weight(1f)) {
                        Text(m.topArtist ?: "–", maxLines = 1, overflow = TextOverflow.Ellipsis)
                        if (m.topSong != null) Text(m.topSong, color = TextSecondary, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    Spacer(Modifier.width(8.dp))
                    Text(hours(m.ms), color = TextSecondary, style = MaterialTheme.typography.bodySmall)
                }
            }
        }

        item {
            Text(
                "A play counts after 30 seconds of a song; artists and albums are ranked by listening time." +
                        (w.since?.let {
                            " Dated history since ${Instant.ofEpochMilli(it).atZone(ZoneId.systemDefault()).toLocalDate().format(DateTimeFormatter.ofPattern("d MMM yyyy"))}: " +
                                    "what was listened before only shows in All time."
                        } ?: ""),
                color = TextSecondary, style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.padding(16.dp),
            )
        }
    }
}

/** Wi-Fi sync: the phone listens while this screen is open; the PC app does the rest. */
@Composable
fun WifiSyncScreen(
    status: SyncServer.Status,
    pairedWith: String?,
    pendingTags: TagFixer.Pending,
    onAllowTags: () -> Unit,
    onStart: () -> Unit,
    onStop: () -> Unit,
    onAskPc: () -> Unit,
    onForget: () -> Unit,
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
                    Modifier.size(84.dp).clip(RoundedCornerShape(42.dp)).background(Accent),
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
        if (pendingTags.songs > 0) item {
            Card(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 16.dp).fillMaxWidth()) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    fun songs(n: Int) = "$n ${if (n == 1) "song" else "songs"}"
                    if (pendingTags.writing) {
                        Text("Updating albums and covers: ${songs(pendingTags.songs)} left", style = MaterialTheme.typography.titleSmall)
                        LinearProgressIndicator(Modifier.fillMaxWidth(), color = Accent, trackColor = Surface2)
                    } else Text("New album and cover waiting: ${songs(pendingTags.songs)}", style = MaterialTheme.typography.titleSmall)
                    if (!pendingTags.writing) Text(
                        if (pendingTags.toAllow > 0)
                            "Fixed on the PC. Android asks you once before the app may change ${songs(pendingTags.toAllow)} it did not save itself. The sound, title and artist stay the same."
                        else "Fixed on the PC. In the player for now: updated when another song plays.",
                        color = TextSecondary, style = MaterialTheme.typography.bodySmall,
                    )
                    if (pendingTags.toAllow > 0) Button(
                        onClick = onAllowTags,
                        colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = Color.Black),
                        modifier = Modifier.fillMaxWidth(),
                    ) { Text("Update ${songs(pendingTags.toAllow)}") }
                }
            }
        }
        item {
            Card(Modifier.padding(horizontal = 16.dp).fillMaxWidth()) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (pairedWith != null) {
                        Text("Paired with $pairedWith", style = MaterialTheme.typography.titleSmall)
                        Button(
                            onClick = onAskPc, enabled = status.running && !status.asking && !status.busy,
                            colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = Color.Black),
                            modifier = Modifier.fillMaxWidth(),
                        ) { Text(if (status.asking) "Waiting for the PC…" else "Sync with PC now") }
                        Text(
                            "MediaDrop Music must be open on the PC, on the same Wi-Fi. Nothing to type there.",
                            color = TextSecondary, style = MaterialTheme.typography.bodySmall,
                        )
                        TextButton(onClick = onForget) { Text("Forget this PC", color = TextSecondary) }
                    } else {
                        Text("Not paired yet", style = MaterialTheme.typography.titleSmall)
                        Text(
                            "After one sync started on the PC with this code, this phone can start the next ones itself (Sync with PC now).",
                            color = TextSecondary, style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
            }
        }
        item {
            Card(Modifier.padding(16.dp).fillMaxWidth()) {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("On the PC", style = MaterialTheme.typography.titleSmall)
                    Text(
                        "Open MediaDrop Music on the PC, choose Sync with phone and type this code (the PC finds the phone by itself). Keep this screen open until it says it is done.\n\n" +
                                "• Songs only on the PC are sent to the phone.\n" +
                                "• Songs downloaded on the phone are copied to the PC.\n" +
                                "• Songs deleted in the app go to the PC's recycle bin.\n" +
                                "• Albums and covers fixed on the PC are updated here (only those, not the sound).\n" +
                                "• Likes, playlists and listening stats are merged both ways. The last change wins: an un-like or a deleted playlist carries over too, and a playlist changed on both sides keeps its latest version.",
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
