package com.mediadrop.music.widget

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.view.KeyEvent
import android.widget.RemoteViews
import androidx.media3.session.MediaButtonReceiver
import com.mediadrop.music.MainActivity
import com.mediadrop.music.MusicApp
import com.mediadrop.music.R
import com.mediadrop.music.data.Track

/** Home screen widget: cover, title, artist, previous / play-pause / next. */
class MusicWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        val app = context.applicationContext as MusicApp
        val last = lastPath(context)?.let { app.repository.library.value.tracks[it] }
        render(context, manager, ids, last ?: lastTrackFromPrefs(context), playing = false)
    }

    companion object {
        private const val PREFS = "widget"

        /** Shows [track] (or the last song shown when null) and the play/pause state. */
        fun update(context: Context, track: Track?, playing: Boolean) {
            val manager = AppWidgetManager.getInstance(context)
            val ids = manager.getAppWidgetIds(ComponentName(context, MusicWidget::class.java))
            if (track != null) remember(context, track)
            if (ids.isEmpty()) return
            render(context, manager, ids, track ?: lastTrackFromPrefs(context), playing)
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
            views.setOnClickPendingIntent(R.id.widget_prev, mediaKey(context, KeyEvent.KEYCODE_MEDIA_PREVIOUS))
            views.setOnClickPendingIntent(R.id.widget_play, mediaKey(context, KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE))
            views.setOnClickPendingIntent(R.id.widget_next, mediaKey(context, KeyEvent.KEYCODE_MEDIA_NEXT))
            manager.updateAppWidget(ids, views)
        }

        /** A media button press, as from a headset: starts the player (and the last queue) if needed. */
        private fun mediaKey(context: Context, code: Int): PendingIntent {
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
