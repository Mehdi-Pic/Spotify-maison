package com.mediadrop.music.data

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import java.io.File
import java.security.MessageDigest

/** Stores downscaled embedded covers on disk, deduplicated by content hash. */
class CoverStore(context: Context) {
    val dir: File = File(context.filesDir, "covers").apply { mkdirs() }

    fun file(key: String): File = File(dir, "$key.jpg")

    /** Saves [bytes] (an embedded picture) and returns its key, or null if it can't be decoded. */
    fun save(bytes: ByteArray): String? {
        val key = hash(bytes)
        val out = file(key)
        if (out.exists()) return key
        return try {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
            if (bounds.outWidth <= 0) return null
            var sample = 1
            while (bounds.outWidth / (sample * 2) >= MAX_SIZE) sample *= 2
            val bmp = BitmapFactory.decodeByteArray(
                bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = sample }
            ) ?: return null
            val scaled = if (bmp.width > MAX_SIZE) {
                val h = bmp.height * MAX_SIZE / bmp.width
                Bitmap.createScaledBitmap(bmp, MAX_SIZE, h, true)
            } else bmp
            val tmp = File(dir, "$key.tmp")
            tmp.outputStream().use { scaled.compress(Bitmap.CompressFormat.JPEG, 88, it) }
            tmp.renameTo(out)
            key
        } catch (_: Throwable) {
            null
        }
    }

    private fun hash(bytes: ByteArray): String {
        val d = MessageDigest.getInstance("SHA-1").digest(bytes)
        return d.joinToString("") { "%02x".format(it) }.take(24)
    }

    companion object {
        const val MAX_SIZE = 600
    }
}
