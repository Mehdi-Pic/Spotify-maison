package com.mediadrop.music.playback

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** Stops the music later: at a time, or when the current song ends. The service acts on it. */
class SleepTimer {
    sealed interface State {
        data class At(val endsAt: Long) : State
        data object EndOfSong : State
    }

    private val _state = MutableStateFlow<State?>(null)
    val state: StateFlow<State?> = _state.asStateFlow()

    fun inMinutes(minutes: Int) {
        _state.value = State.At(System.currentTimeMillis() + minutes * 60_000L)
    }

    fun endOfSong() {
        _state.value = State.EndOfSong
    }

    fun cancel() {
        _state.value = null
    }
}
