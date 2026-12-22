package com.mediadrop.music.widget

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.Log
import android.view.KeyEvent
import android.widget.RemoteViews
import androidx.media3.session.MediaButtonReceiver
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import com.mediadrop.music.MainActivity
import com.mediadrop.music.MusicApp
import com.mediadrop.music.R
import com.mediadrop.music.data.Track
import com.mediadrop.music.playback.PlaybackService
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.guava.await
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** Home screen widget: cover, title, artist, previous / play-pause / next. */
class MusicWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        val app = context.applicationContext as MusicApp
        val last = lastPath(context)?.let { app.repository.library.value.tracks[it] }
        render(context, manager, ids, last ?: lastTrackFromPrefs(context), playing = false)
    }

    override fun onReceive(context: Context, intent: Intent) {
        when (intent.action) {
            ACTION_NEXT -> skip(context, next = true)
            ACTION_PREVIOUS -> skip(context, next = false)
            else -> super.onReceive(context, intent)
        }
    }

    /**
     * Next / previous, through a short-lived controller: Media3's button receiver drops every
     * key but play. When the player is not running it brings the last queue back first, paused.
     */
    private fun skip(context: Context, next: Boolean) {
        val app = context.applicationContext
        val done = goAsync()
        CoroutineScope(Dispatchers.Main).launch {
            try {
                withTimeoutOrNull(8_000) {
                    val token = SessionToken(app, ComponentName(app, PlaybackService::class.java))
                    val c = MediaController.Builder(app, token).buildAsync().await()
                    try {
                        withTimeoutOrNull(4_000) { while (c.mediaItemCount == 0) delay(50) }
                        if (next) c.seekToNext() else c.seekToPrevious()
                        delay(500) // the player saves its place and draws the widget before it may stop
                    } finally {
                        c.release()
                    }
                }
            } catch (e: Exception) {
                Log.w("MusicWidget", "Could not skip", e)
            } finally {
                done.finish()
            }
        }
    }

    companion object {
        private const val PREFS = "widget"
        private const val ACTION_NEXT = "com.mediadrop.music.widget.NEXT"
        private const val ACTION_PREVIOUS = "com.mediadrop.music.widget.PREVIOUS"

        /** Shows [track] (or the last song shown when null) and the play/pause state. */
        fun update(context: Context, track: Track?, playing: Boolean) {
            val manager = AppWidgetManager.getInstance(context)
            val ids = manager.getAppWidgetIds(ComponentName(context, MusicWidget::class.java))
            if (track != null) remember(context, track)
            if (ids.isEmpty()) return
            render(context, manager, ids, track ?: lastTrackFromPrefs(context), playing)
        }

        /** The library changed (a new cover): the same song again, as it is now. */
        fun refresh(context: Context) {
            val app = context.applicationContext as MusicApp
            val track = lastPath(context)?.let { app.repository.library.value.tracks[it] } ?: return
            update(context, track, app.playing)
        }

        private fun remember(context: Context, t: Track) {
            context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
                .putString("path", t.path).putString("title", t.title).putString("artist", t.artist)
                .putString("cover", t.coverKey).apply()
        }

        private fun lastPath(context: Context) =
            context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString("path", null)

        private fun lastTrackFromPrefs(context: Context): Track? {
            val sp = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            val path = sp.getString("path", null) ?: return null
            return Track(path, sp.getString("title", "")!!, sp.getString("artist", "")!!, "", 0, sp.getString("cover", null), 0, 0)
        }

        private fun render(context: Context, manager: AppWidgetManager, ids: IntArray, track: Track?, playing: Boolean) {
            val views = RemoteViews(context.packageName, R.layout.widget_player)
            if (track != null) {
                views.setTextViewText(R.id.widget_title, track.title)
                views.setTextViewText(R.id.widget_artist, track.artist)
                val cover = track.coverKey?.let { cover(context, it) }
                if (cover != null) views.setImageViewBitmap(R.id.widget_cover, cover)
                else views.setImageViewResource(R.id.widget_cover, R.drawable.ic_w_note)
            } else {
                views.setTextViewText(R.id.widget_title, context.getString(R.string.app_name))
                views.setTextViewText(R.id.widget_artist, context.getString(R.string.widget_idle))
                views.setImageViewResource(R.id.widget_cover, R.drawable.ic_w_note)
            }
            views.setImageViewResource(R.id.widget_play, if (playing) R.drawable.ic_w_pause else R.drawable.ic_w_play)
            val open = PendingIntent.getActivity(
                context, 0,
                Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
            views.setOnClickPendingIntent(R.id.widget_root, open)
            views.setOnClickPendingIntent(R.id.widget_prev, skipIntent(context, ACTION_PREVIOUS))
            views.setOnClickPendingIntent(R.id.widget_play, playPause(context))
            views.setOnClickPendingIntent(R.id.widget_next, skipIntent(context, ACTION_NEXT))
            manager.updateAppWidget(ids, views)
        }

        private fun skipIntent(context: Context, action: String): PendingIntent =
            PendingIntent.getBroadcast(
                context, 0, Intent(context, MusicWidget::class.java).setAction(action),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )

        /** The play/pause button, as from a headset: starts the player (and the last queue) if needed. */
        private fun playPause(context: Context): PendingIntent {
            val code = KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE
            val intent = Intent(Intent.ACTION_MEDIA_BUTTON)
                .setComponent(ComponentName(context, MediaButtonReceiver::class.java))
                .putExtra(Intent.EXTRA_KEY_EVENT, KeyEvent(KeyEvent.ACTION_DOWN, code))
            return PendingIntent.getBroadcast(context, code, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        }

        private fun cover(context: Context, key: String): Bitmap? = runCatching {
            val file = (context.applicationContext as MusicApp).covers.file(key)
            if (!file.exists()) return null
            val opts = BitmapFactory.Options().apply { inSampleSize = 4 }
            BitmapFactory.decodeFile(file.path, opts)
        }.getOrNull()
    }
}
