package com.mediadrop.music

import com.mediadrop.music.sync.SyncAuth
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Same values as `pc/core/src/sync/pair.rs`: the phone and the PC sign alike. */
class SyncAuthTest {
    private val token = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f"
    private val nonce = "00112233445566778899aabbccddeeff"

    @Test
    fun hmacMatchesRfc4231() {
        assertEquals(
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843",
            SyncAuth.hex(SyncAuth.hmac("Jefe".toByteArray(), "what do ya want for nothing?".toByteArray())),
        )
    }

    @Test
    fun requestAndAuthMatchThePc() {
        assertEquals(
            "MEDIADROP_SYNC_REQUEST 1 phone1 1700000000000 $nonce 47680 0bca71283742b1d051d9f7bbba1f8d45644206a93329ce8003f0a95b51ebcfc7",
            SyncAuth.requestLine(token, "phone1", 1_700_000_000_000, nonce, 47680),
        )
        assertEquals("$nonce:7051914aae6b627e5164259d192cbfdc5a1fd3379ca08718e6af5a7828ba2db5", SyncAuth.authValue(token, nonce))
    }

    @Test
    fun authHoldsForItsNonceAndTokenOnly() {
        val v = SyncAuth.authValue(token, nonce)!!
        assertTrue(SyncAuth.checkAuth(v, token, nonce))
        assertTrue(SyncAuth.checkAuth(" $v ", token, nonce))
        assertFalse(SyncAuth.checkAuth(v, token, "ffeeddccbbaa99887766554433221100"))
        assertFalse(SyncAuth.checkAuth(v, "ff".repeat(32), nonce))
        assertFalse(SyncAuth.checkAuth(v, token, null))
        assertFalse(SyncAuth.checkAuth(v, token, ""))
        assertFalse(SyncAuth.checkAuth(v, null, nonce))
        assertFalse(SyncAuth.checkAuth(null, token, nonce))
        assertFalse(SyncAuth.checkAuth("", token, nonce))
    }

    @Test
    fun onlyAProperPairingIsKept() {
        assertTrue(SyncAuth.validPairing(token, "pc1"))
        assertFalse(SyncAuth.validPairing("abcd", "pc1"))
        assertFalse(SyncAuth.validPairing("zz".repeat(32), "pc1"))
        assertFalse(SyncAuth.validPairing(token, ""))
        assertFalse(SyncAuth.validPairing(token, "a b"))
        // A token that is not 32 bytes signs nothing.
        assertNull(SyncAuth.requestLine("abcd", "phone1", 1, nonce, 47680))
    }

    @Test
    fun pollsAreRecognised() {
        assertEquals("pc1", SyncAuth.pollFrom("MEDIADROP_PC pc1"))
        assertEquals("pc1", SyncAuth.pollFrom(" MEDIADROP_PC pc1 \n"))
        assertNull(SyncAuth.pollFrom("MEDIADROP_DISCOVER"))
        assertNull(SyncAuth.pollFrom("MEDIADROP_PC "))
        assertNull(SyncAuth.pollFrom("MEDIADROP_PCX pc1"))
    }

    @Test
    fun randomValuesDiffer() {
        val a = SyncAuth.randomHex(16)
        assertEquals(32, a.length)
        assertNotEquals(a, SyncAuth.randomHex(16))
    }
}
