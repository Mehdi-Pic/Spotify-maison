package com.mediadrop.music.data

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import java.io.File
import java.io.FileNotFoundException

/**
 * Read-only access to the downscaled cover cache, so system media surfaces (SystemUI, lock screen)
 * can load artwork URIs. Only serves `<sha1-prefix>.jpg` files from the covers folder; names are
 * content hashes, so a cover can only be fetched by someone who already knows the image.
 */
class CoverProvider : ContentProvider() {
    override fun onCreate() = true

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        if (mode != "r") throw SecurityException("Read only")
        val name = uri.lastPathSegment ?: throw FileNotFoundException()
        if (uri.pathSegments.size != 1 || !NAME.matches(name)) throw FileNotFoundException(name)
        val file = File(File(context!!.filesDir, "covers"), name)
        if (!file.isFile) throw FileNotFoundException(name)
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
    }

    override fun getType(uri: Uri) = "image/jpeg"
    override fun query(u: Uri, p: Array<out String>?, s: String?, a: Array<out String>?, o: String?): Cursor? = null
    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun delete(uri: Uri, s: String?, a: Array<out String>?) = 0
    override fun update(uri: Uri, v: ContentValues?, s: String?, a: Array<out String>?) = 0

    companion object {
        const val AUTHORITY = "com.mediadrop.music.covers"
        private val NAME = Regex("^[0-9a-f]{24}[.]jpg$")
        fun uri(key: String): Uri = Uri.parse("content://$AUTHORITY/$key.jpg")
    }
}
