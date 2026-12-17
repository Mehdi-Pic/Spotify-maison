package com.mediadrop.music.data

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch

/**
 * Liked and hidden songs as the app shows them (file paths), stored as song keys so they
 * survive moving or renaming files. Old path entries become keys once the library is scanned.
 */
class Marks(private val prefs: Prefs, private val repo: LibraryRepository, scope: CoroutineScope) {

    /** One path per liked song, most recently liked first. */
    val liked: StateFlow<List<String>> = combine(repo.library, prefs.liked) { lib, refs ->
        refs.mapNotNull { firstPath(lib, it) }.distinct()
    }.stateIn(scope, SharingStarted.Eagerly, emptyList())

    /** Every file of a liked song (a song copied in two folders is liked in both). */
    val likedPaths: StateFlow<Set<String>> = combine(repo.library, prefs.liked) { lib, refs ->
        refs.flatMapTo(HashSet()) { allPaths(lib, it) }
    }.stateIn(scope, SharingStarted.Eagerly, emptySet())

    /** Every file of a hidden song. */
    val hidden: StateFlow<Set<String>> = combine(repo.library, prefs.hidden) { lib, refs ->
        refs.flatMapTo(HashSet()) { allPaths(lib, it) }
    }.stateIn(scope, SharingStarted.Eagerly, emptySet())

    init {
        // Lists from older versions hold paths: store the song key instead.
        scope.launch { repo.library.collect(::migrate) }
    }

    private fun isPath(ref: String) = ref.startsWith("/")

    private fun firstPath(lib: Library, ref: String): String? =
        if (isPath(ref)) ref.takeIf { it in lib.tracks } else lib.byKey[ref]?.firstOrNull()

    private fun allPaths(lib: Library, ref: String): List<String> =
        if (isPath(ref)) listOfNotNull(ref.takeIf { it in lib.tracks }) else lib.byKey[ref].orEmpty()

    private fun keyOf(path: String): String = repo.library.value.tracks[path]?.key ?: path

    private fun migrate(lib: Library) {
        if (lib.tracks.isEmpty()) return
        fun conv(ref: String) = if (isPath(ref)) lib.tracks[ref]?.key ?: ref else ref
        prefs.setLiked(prefs.liked.value.map(::conv))
        prefs.setHiddenRefs(prefs.hidden.value.mapTo(LinkedHashSet(), ::conv))
    }

    fun toggleLike(path: String) {
        val key = keyOf(path)
        val cur = prefs.liked.value
        if (path in likedPaths.value) prefs.setLiked(cur.filter { it != key && it != path })
        else prefs.setLiked(listOf(key) + cur)
    }

    fun like(keys: Collection<String>) {
        prefs.setLiked((keys.toList() + prefs.liked.value).distinct())
    }

    fun setHidden(path: String, hide: Boolean) {
        val key = keyOf(path)
        val cur = prefs.hidden.value
        prefs.setHiddenRefs(if (hide) cur + key else cur - key - path)
    }

    /** A deleted file: forget its song unless another copy of it is still in the library. */
    fun forget(path: String, key: String) {
        val lib = repo.library.value
        if (lib.byKey[key].orEmpty().any { it != path }) return
        prefs.setLiked(prefs.liked.value.filter { it != key && it != path })
        prefs.setHiddenRefs(prefs.hidden.value - key - path)
    }
}
