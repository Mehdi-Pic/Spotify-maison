package com.mediadrop.music.ui.components

import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.DragHandle
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.ui.zIndex
import com.mediadrop.music.ui.theme.TextSecondary
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Content type of the rows that can be dragged (other rows of the list stay put). */
const val REORDERABLE = "reorderable"

/**
 * Drag and drop in a LazyColumn: the row follows the finger by its handle; when it passes over
 * a neighbour, [onMove] swaps them in the caller's list; [onDrop] reports the whole move once.
 * Near the top or bottom edge the list scrolls.
 */
class ReorderState(
    private val list: LazyListState,
    private val scope: CoroutineScope,
    var onMove: (from: Any, to: Any) -> Unit,
    var onDrop: (key: Any) -> Unit,
) {
    var dragging by mutableStateOf<Any?>(null)
        private set
    var offset by mutableFloatStateOf(0f)
        private set
    private var scroller: Job? = null

    fun start(key: Any) {
        dragging = key
        offset = 0f
        scroller = scope.launch {
            // Keeps scrolling while the row is held near an edge.
            while (true) {
                delay(16)
                val info = list.layoutInfo
                val cur = info.visibleItemsInfo.firstOrNull { it.key == dragging } ?: continue
                val top = cur.offset + offset
                val bottom = top + cur.size
                val speed = when {
                    top < info.viewportStartOffset + 40 -> -12f
                    bottom > info.viewportEndOffset - 40 -> 12f
                    else -> 0f
                }
                if (speed != 0f) {
                    val used = list.scrollBy(speed)
                    offset += used
                    check()
                }
            }
        }
    }

    fun drag(dy: Float) {
        offset += dy
        check()
    }

    private fun check() {
        val key = dragging ?: return
        val items = list.layoutInfo.visibleItemsInfo
        val cur = items.firstOrNull { it.key == key } ?: return
        val center = cur.offset + offset + cur.size / 2f
        val target = items.firstOrNull {
            it.key != key && it.contentType == REORDERABLE && center > it.offset && center < it.offset + it.size
        } ?: return
        onMove(key, target.key)
        // The row now sits where the target was: keep it under the finger.
        offset -= (target.offset - cur.offset)
    }

    fun end() {
        scroller?.cancel()
        val key = dragging
        dragging = null
        offset = 0f
        if (key != null) onDrop(key)
    }
}

@Composable
fun rememberReorderState(
    list: LazyListState,
    onMove: (from: Any, to: Any) -> Unit,
    onDrop: (key: Any) -> Unit,
): ReorderState {
    val scope = rememberCoroutineScope()
    return remember(list) { ReorderState(list, scope, onMove, onDrop) }.also {
        // The callbacks capture fresh state at each composition.
        it.onMove = onMove
        it.onDrop = onDrop
    }
}

/** The dragged row floats above the others. */
fun Modifier.draggedRow(state: ReorderState, key: Any): Modifier =
    if (state.dragging == key) zIndex(1f).graphicsLayer { translationY = state.offset; shadowElevation = 16f }
    else this

/** The handle that drags a row. */
@Composable
fun DragHandle(state: ReorderState, key: Any) {
    Icon(
        Icons.Rounded.DragHandle, "Drag to reorder", tint = TextSecondary,
        modifier = Modifier.padding(horizontal = 12.dp).size(24.dp).pointerInput(key) {
            detectDragGestures(
                onDragStart = { state.start(key) },
                onDrag = { change, amount -> change.consume(); state.drag(amount.y) },
                onDragEnd = { state.end() },
                onDragCancel = { state.end() },
            )
        },
    )
}
