package com.mediadrop.music.data

import android.app.RecoverableSecurityException
import android.content.ContentUris
import android.content.Context
import android.content.IntentSender
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.provider.MediaStore
import android.util.Log
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import java.io.File
import kotlin.coroutines.resume

/**
 * Deletes music files from the phone. They were copied there by adb, so the app does not own
 * them: on Android 10+ the deletion goes through MediaStore and the system asks the user.
 */
class TrackDeleter(private val context: Context) {
    sealed interface Step {
        /** The system must confirm: launch this, then call [afterConfirm] if the user agreed. */
        data class Confirm(val intentSender: IntentSender) : Step
        data object Done : Step
        data class Failed(val reason: String) : Step
    }

    /** Android 11+: the system dialog is the only confirmation. Older: the app asks first. */
    val systemConfirms: Boolean get() = Build.VERSION.SDK_INT >= 30

    /** Starts deleting [path]: returns the system confirmation to show, or the outcome. */
    suspend fun start(path: String): Step = withContext(Dispatchers.IO) {
        try {
            when {
                // Already removed by another app or by hand: only the app's records are left.
                !File(path).exists() -> Step.Done
                Build.VERSION.SDK_INT >= 30 -> {
                    val uri = findUri(path) ?: return@withContext Step.Failed("not in the media library")
                    Step.Confirm(MediaStore.createDeleteRequest(context.contentResolver, listOf(uri)).intentSender)
                }
                Build.VERSION.SDK_INT == 29 -> deleteQ(path)
                else -> deleteLegacy(path)
            }
        } catch (e: Exception) {
            Log.w(TAG, "Delete failed for $path", e)
            Step.Failed(e.message ?: e.javaClass.simpleName)
        }
    }

    /** After the user agreed in the system dialog. */
    suspend fun afterConfirm(path: String): Step = withContext(Dispatchers.IO) {
        try {
            if (Build.VERSION.SDK_INT == 29 && File(path).exists()) deleteQ(path)
            else if (File(path).exists()) Step.Failed("the file is still there")
            else Step.Done
        } catch (e: Exception) {
            Log.w(TAG, "Delete failed for $path", e)
            Step.Failed(e.message ?: e.javaClass.simpleName)
        }
    }

    suspend fun isGone(path: String): Boolean = withContext(Dispatchers.IO) { !File(path).exists() }

    /** MediaStore content URI of an audio file, scanning the file first if it is not indexed. */
    suspend fun findUri(path: String): Uri? = query(path) ?: run {
        scan(path)
        query(path)
    }

    private fun query(path: String): Uri? {
        @Suppress("DEPRECATION")
        val dataCol = MediaStore.Audio.Media.DATA
        val base = MediaStore.Audio.Media.EXTERNAL_CONTENT_URI
        return context.contentResolver.query(
            base, arrayOf(MediaStore.Audio.Media._ID), "$dataCol = ?", arrayOf(path), null
        )?.use { c -> if (c.moveToFirst()) ContentUris.withAppendedId(base, c.getLong(0)) else null }
    }

    private suspend fun scan(path: String) = suspendCancellableCoroutine { cont ->
        MediaScannerConnection.scanFile(context, arrayOf(path), null) { _, _ ->
            if (cont.isActive) cont.resume(Unit)
        }
    }

    /** Android 10: deleting another app's file throws until the user allows it. */
    private suspend fun deleteQ(path: String): Step {
        val uri = findUri(path) ?: return Step.Failed("not in the media library")
        return try {
            context.contentResolver.delete(uri, null, null)
            if (File(path).exists()) Step.Failed("the file is still there") else Step.Done
        } catch (e: SecurityException) {
            if (Build.VERSION.SDK_INT >= 29 && e is RecoverableSecurityException) {
                Step.Confirm(e.userAction.actionIntent.intentSender)
            } else throw e
        }
    }

    /** Android 9 and older: plain file access (WRITE_EXTERNAL_STORAGE), then drop the index entry. */
    private fun deleteLegacy(path: String): Step {
        val file = File(path)
        if (file.exists() && !file.delete()) return Step.Failed("permission denied")
        @Suppress("DEPRECATION")
        context.contentResolver.delete(
            MediaStore.Audio.Media.EXTERNAL_CONTENT_URI, "${MediaStore.Audio.Media.DATA} = ?", arrayOf(path)
        )
        return Step.Done
    }

    /**
     * Notes a deleted file for sync-phone.cmd, as its path relative to the music folder, one
     * UTF-8 line each, in the app's own folder that adb can read
     * (/sdcard/Android/data/com.mediadrop.music/files/deleted.txt).
     */
    fun record(root: String, path: String) {
        val prefix = root.trimEnd('/') + "/"
        if (!path.startsWith(prefix)) {
            Log.w(TAG, "Not under the music folder, not recorded: $path")
            return
        }
        val dir = context.getExternalFilesDir(null) ?: return
        try {
            File(dir, DELETED_LOG).appendText(path.removePrefix(prefix) + "\n", Charsets.UTF_8)
        } catch (e: Exception) {
            Log.w(TAG, "Could not record the deletion of $path", e)
        }
    }

    companion object {
        private const val TAG = "TrackDeleter"
        const val DELETED_LOG = "deleted.txt"
    }
}
