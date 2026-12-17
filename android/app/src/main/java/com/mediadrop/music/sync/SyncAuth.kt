package com.mediadrop.music.sync

import java.security.MessageDigest
import java.security.SecureRandom
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec

/**
 * Pairing with the PC, and a sync started from the phone ("Sync with PC now"). Plain Kotlin, no
 * Android: unit-tested on the JVM (SyncAuthTest), with the same test values as the PC's
 * `pc/core/src/sync/pair.rs`, which documents the protocol.
 *
 * - The first sync made with the code pairs the phone: the PC sends a random 32-byte token, its
 *   id and name (POST /pair, accepted with the code only).
 * - "Sync with PC now" makes a request: phone id, time, a random nonce and the sync port, signed
 *   with HMAC-SHA256 and the token. The paired PC asks for it every two seconds
 *   ("MEDIADROP_PC <pc id>" on the discovery port); the phone answers it. Neither the token nor the
 *   code is ever sent.
 * - The PC then syncs with `X-MediaDrop-Auth: <nonce>:<HMAC(token, "MEDIADROP_AUTH|<nonce>")>`
 *   instead of the code, valid for that request's nonce only.
 */
object SyncAuth {
    const val POLL = "MEDIADROP_PC"
    const val REQUEST = "MEDIADROP_SYNC_REQUEST"
    const val AUTH_HEADER = "x-mediadrop-auth"

    /** The PC this phone is paired with. */
    data class Pairing(val token: String, val pcId: String, val pcName: String, val pcAddress: String)

    fun hmac(key: ByteArray, msg: ByteArray): ByteArray =
        Mac.getInstance("HmacSHA256").run { init(SecretKeySpec(key, "HmacSHA256")); doFinal(msg) }

    fun hex(b: ByteArray): String = b.joinToString("") { "%02x".format(it.toInt() and 0xff) }

    fun unhex(s: String): ByteArray? {
        if (s.length % 2 != 0) return null
        return ByteArray(s.length / 2) { i -> s.substring(2 * i, 2 * i + 2).toIntOrNull(16)?.toByte() ?: return null }
    }

    fun randomHex(bytes: Int): String = hex(ByteArray(bytes).also { SecureRandom().nextBytes(it) })

    /** Equal without telling, by its timing, how much of it matched. */
    private fun same(a: String, b: String) = MessageDigest.isEqual(a.toByteArray(), b.toByteArray())

    private fun mac(token: String, msg: String): String? {
        val key = unhex(token)?.takeIf { it.size == 32 } ?: return null
        return hex(hmac(key, msg.toByteArray()))
    }

    /** A token and a PC id the phone can keep (sent by the PC in POST /pair). */
    fun validPairing(token: String, pcId: String): Boolean =
        unhex(token)?.size == 32 && pcId.isNotBlank() && pcId.length <= 64 && pcId.none { it.isWhitespace() }

    /** The answer to the PC's poll: "MEDIADROP_SYNC_REQUEST 1 <phone id> <time> <nonce> <port> <hmac>". */
    fun requestLine(token: String, phoneId: String, time: Long, nonce: String, port: Int): String? {
        val m = mac(token, "$REQUEST|1|$phoneId|$time|$nonce|$port") ?: return null
        return "$REQUEST 1 $phoneId $time $nonce $port $m"
    }

    /** The PC id in a poll ("MEDIADROP_PC <id>"), or null for anything else. */
    fun pollFrom(text: String): String? =
        text.trim().takeIf { it.startsWith("$POLL ") }?.substring(POLL.length + 1)?.trim()?.takeIf { it.isNotEmpty() }

    fun authValue(token: String, nonce: String): String? = mac(token, "MEDIADROP_AUTH|$nonce")?.let { "$nonce:$it" }

    /** Whether [value] (the X-MediaDrop-Auth header) proves the pairing for the request with [nonce]. */
    fun checkAuth(value: String?, token: String?, nonce: String?): Boolean {
        if (value.isNullOrBlank() || token == null || nonce.isNullOrEmpty()) return false
        val want = authValue(token, nonce) ?: return false
        return same(want, value.trim())
    }
}
