package com.mediadrop.music

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.core.content.ContextCompat
import com.mediadrop.music.ui.MainViewModel
import com.mediadrop.music.ui.MusicRoot
import com.mediadrop.music.ui.components.CoverCache
import com.mediadrop.music.ui.theme.MediaDropTheme

class MainActivity : ComponentActivity() {
    /** The same instance the screens get from viewModel(). */
    private val vm: MainViewModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(android.graphics.Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.dark(android.graphics.Color.TRANSPARENT),
        )
        super.onCreate(savedInstanceState)
        CoverCache.store = (application as MusicApp).covers
        setContent {
            MediaDropTheme {
                MusicRoot(
                    hasAudioPermission = { hasPermission(audioPermission) },
                    openAppSettings = {
                        startActivity(
                            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null))
                        )
                    },
                )
            }
        }
        handle(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handle(intent)
    }

    /** A link shared from another app, or the download notification. */
    private fun handle(intent: Intent?) {
        // Once only: a recreated activity gets the same intent back.
        if (intent == null || intent.getBooleanExtra(EXTRA_HANDLED, false)) return
        intent.putExtra(EXTRA_HANDLED, true)
        when {
            intent.action == Intent.ACTION_SEND ->
                intent.getStringExtra(Intent.EXTRA_TEXT)?.let { vm.openDownload(shared = it) }
            intent.getBooleanExtra(EXTRA_OPEN_DOWNLOADS, false) -> vm.openDownload()
        }
    }

    override fun onStart() {
        super.onStart()
        (application as MusicApp).player.connect()
    }

    override fun onStop() {
        // Unbind from the playback service while in the background, so it can stop itself
        // (and drop its notification) when playback is paused and the task is removed.
        (application as MusicApp).player.disconnect()
        super.onStop()
    }

    private fun hasPermission(p: String) =
        ContextCompat.checkSelfPermission(this, p) == PackageManager.PERMISSION_GRANTED

    companion object {
        const val EXTRA_OPEN_DOWNLOADS = "open_downloads"
        private const val EXTRA_HANDLED = "mediadrop_handled"

        val audioPermission: String =
            if (Build.VERSION.SDK_INT >= 33) Manifest.permission.READ_MEDIA_AUDIO
            else Manifest.permission.READ_EXTERNAL_STORAGE

        val requestedPermissions: Array<String> =
            if (Build.VERSION.SDK_INT >= 33) arrayOf(audioPermission, Manifest.permission.POST_NOTIFICATIONS)
            else if (Build.VERSION.SDK_INT <= 28) arrayOf(audioPermission, Manifest.permission.WRITE_EXTERNAL_STORAGE)
            else arrayOf(audioPermission)
    }
}
