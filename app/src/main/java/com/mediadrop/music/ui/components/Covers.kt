package com.mediadrop.music.ui.components

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.MusicNote
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.palette.graphics.Palette
import com.mediadrop.music.data.CoverStore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** In-memory cache of decoded covers, shared by every screen. */
object CoverCache {
    lateinit var store: CoverStore
    private val bitmaps = object : LruCache<String, Bitmap>(48 * 1024 * 1024) {
        override fun sizeOf(key: String, value: Bitmap) = value.byteCount
    }
    private val colors = HashMap<String, Color>()

    /** Keeps white text readable on top of the gradient. */
    private fun darken(c: Color): Color {
        var out = c
        while (out.luminance() > 0.12f) out = lerp(out, Color.Black, 0.15f)
        return out
    }

    fun peek(key: String): Bitmap? = bitmaps.get(key)

    suspend fun load(key: String): Bitmap? = peek(key) ?: withContext(Dispatchers.IO) {
        try {
            BitmapFactory.decodeFile(store.file(key).path)?.also { bitmaps.put(key, it) }
        } catch (_: Throwable) {
            null
        }
    }

    /** A dark-ish dominant color for gradient backgrounds. */
    suspend fun color(key: String): Color? {
        synchronized(colors) { colors[key] }?.let { return it }
        val bmp = load(key) ?: return null
        val c = withContext(Dispatchers.Default) {
            val p = Palette.from(bmp).maximumColorCount(16).generate()
            val swatch = p.darkVibrantSwatch ?: p.vibrantSwatch ?: p.dominantSwatch ?: p.mutedSwatch
            swatch?.rgb?.let { darken(Color(it)) }
        } ?: return null
        synchronized(colors) { colors[key] = c }
        return c
    }
}

private val placeholderBrushes = listOf(
    listOf(Color(0xFF4A2B8C), Color(0xFF1E1340)),
    listOf(Color(0xFF0F6E4B), Color(0xFF083326)),
    listOf(Color(0xFF8C2B4A), Color(0xFF3A1220)),
    listOf(Color(0xFF2B5C8C), Color(0xFF10263A)),
)

@Composable
fun CoverImage(
    key: String?,
    modifier: Modifier = Modifier,
    corner: Dp = 6.dp,
    seed: String = key ?: "",
    icon: ImageVector = Icons.Rounded.MusicNote,
) {
    val image by produceState<ImageBitmap?>(
        initialValue = key?.let { CoverCache.peek(it)?.asImageBitmap() }, key
    ) {
        value = key?.let { CoverCache.load(it)?.asImageBitmap() }
    }
    Box(modifier.clip(RoundedCornerShape(corner)), contentAlignment = Alignment.Center) {
        val img = image
        if (img != null) {
            Image(img, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        } else {
            val colors = placeholderBrushes[(seed.hashCode() and 0x7fffffff) % placeholderBrushes.size]
            Box(
                Modifier.fillMaxSize().background(Brush.linearGradient(colors)),
                contentAlignment = Alignment.Center
            ) {
                Icon(icon, null, tint = Color.White.copy(alpha = 0.85f), modifier = Modifier.fillMaxSize(0.4f))
            }
        }
    }
}

/** 2x2 mosaic when four distinct covers exist, else the first cover. */
@Composable
fun MosaicCover(keys: List<String>, modifier: Modifier = Modifier, corner: Dp = 6.dp, seed: String = "") {
    if (keys.size < 4) {
        CoverImage(keys.firstOrNull(), modifier, corner, seed = seed)
        return
    }
    Column(modifier.clip(RoundedCornerShape(corner))) {
        for (r in 0..1) Row(Modifier.weight(1f).fillMaxWidth()) {
            for (c in 0..1) CoverImage(keys[r * 2 + c], Modifier.weight(1f).fillMaxSize(), 0.dp)
        }
    }
}

/** Remembers the gradient color for a cover, animating from a neutral fallback. */
@Composable
fun rememberCoverColor(key: String?, fallback: Color = Color(0xFF3A3A3A)): Color {
    var color by remember { mutableStateOf(fallback) }
    LaunchedEffect(key) {
        color = key?.let { CoverCache.color(it) } ?: fallback
    }
    return color
}
