package com.mediadrop.music.sync

import android.content.Context
import android.net.ConnectivityManager
import android.net.wifi.WifiManager
import android.os.Build
import android.util.Log
import com.mediadrop.music.MusicApp
import com.mediadrop.music.data.TrackDeleter
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import java.io.BufferedInputStream
import java.io.File
import java.io.InputStream
import java.io.OutputStream
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.Inet4Address
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.URLDecoder
import kotlin.random.Random

/**
 * Wi-Fi sync with the PC (sync-wifi.cmd): while the sync screen is open, the phone answers on
 * port 47680. The PC lists the phone's songs, sends the ones the phone lacks, fetches the ones
 * downloaded on the phone, and learns which songs were deleted in the app. Every request carries
 * the 6-digit code shown on the screen. The PC finds the phone with a UDP broadcast on 47681.
 */
class SyncServer(private val app: MusicApp) {
    data class Status(
        val running: Boolean = false,
        val address: String? = null,
        val code: String = "",
        val busy: Boolean = false,
        val log: List<String> = emptyList(),
    )

    private val _status = MutableStateFlow(Status())
    val status: StateFlow<Status> = _status.asStateFlow()

    private var scope: CoroutineScope? = null
    private var server: ServerSocket? = null
    private var udp: DatagramSocket? = null
    private var multicast: WifiManager.MulticastLock? = null

    fun start() {
        if (_status.value.running) return
        val s = CoroutineScope(SupervisorJob() + Dispatchers.IO)
        scope = s
        val code = "%06d".format(Random.nextInt(0, 1_000_000))
        _status.value = Status(running = true, address = wifiAddress(), code = code, log = listOf("Waiting for the PC…"))
        try {
            server = ServerSocket().apply { reuseAddress = true; bind(InetSocketAddress(PORT)) }
        } catch (e: Exception) {
            Log.e(TAG, "Port $PORT unavailable", e)
            log("Could not open port $PORT: ${e.message}")
            return
        }
        s.launch { acceptLoop() }
        s.launch { discoveryLoop() }
    }

    fun stop() {
        scope?.cancel()
        scope = null
        runCatching { server?.close() }
        runCatching { udp?.close() }
        server = null
        udp = null
        runCatching { multicast?.release() }
        multicast = null
        _status.value = Status()
    }

    private fun log(line: String) {
        val cur = _status.value
        _status.value = cur.copy(log = (cur.log + line).takeLast(200))
    }

    private fun wifiAddress(): String? {
        val cm = app.getSystemService(ConnectivityManager::class.java) ?: return null
        val net = cm.activeNetwork ?: return null
        return cm.getLinkProperties(net)?.linkAddresses
            ?.map { it.address }
            ?.firstOrNull { it is Inet4Address && !it.isLoopbackAddress }?.hostAddress
    }

    private suspend fun acceptLoop() {
        val srv = server ?: return
        val s = scope ?: return
        while (s.isActive) {
            val sock = try { srv.accept() } catch (_: Exception) { return }
            s.launch {
                try {
                    sock.use { handle(it) }
                } catch (e: Exception) {
                    Log.w(TAG, "Request failed", e)
                }
            }
        }
    }

    /** Answers "MEDIADROP_DISCOVER" broadcasts with "MEDIADROP <port> <phone model>". */
    private fun discoveryLoop() {
        try {
            val wifi = app.applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
            multicast = wifi?.createMulticastLock("mediadrop-sync")?.apply { setReferenceCounted(false); acquire() }
            val sock = DatagramSocket(null).apply { reuseAddress = true; broadcast = true; bind(InetSocketAddress(DISCOVERY_PORT)) }
            udp = sock
            val buf = ByteArray(256)
            while (scope?.isActive == true) {
                val p = DatagramPacket(buf, buf.size)
                sock.receive(p)
                if (String(p.data, 0, p.length).trim() != "MEDIADROP_DISCOVER") continue
                val reply = "MEDIADROP $PORT ${Build.MODEL}".toByteArray()
                sock.send(DatagramPacket(reply, reply.size, p.address, p.port))
            }
        } catch (e: Exception) {
            if (scope?.isActive == true) Log.w(TAG, "Discovery stopped", e)
        }
    }

    // ---- HTTP ----------------------------------------------------------------------------------

    private class Request(val method: String, val path: String, val query: Map<String, String>, val headers: Map<String, String>, val body: InputStream) {
        val length get() = headers["content-length"]?.toLongOrNull() ?: 0L
    }

    private fun readLine(input: InputStream): String? {
        val sb = StringBuilder()
        while (true) {
            val c = input.read()
            if (c < 0) return if (sb.isEmpty()) null else sb.toString()
            if (c == '\n'.code) return sb.toString().trimEnd('\r')
            sb.append(c.toChar())
            if (sb.length > 8192) throw IllegalStateException("Header too long")
        }
    }

    private fun parse(input: InputStream): Request? {
        val first = readLine(input) ?: return null
        val parts = first.split(' ')
        if (parts.size < 2) return null
        val headers = HashMap<String, String>()
        while (true) {
            val line = readLine(input) ?: break
            if (line.isEmpty()) break
            val i = line.indexOf(':')
            if (i > 0) headers[line.substring(0, i).trim().lowercase()] = line.substring(i + 1).trim()
        }
        val target = parts[1]
        val path = target.substringBefore('?')
        val query = target.substringAfter('?', "").split('&').filter { it.contains('=') }.associate {
            URLDecoder.decode(it.substringBefore('='), "UTF-8") to URLDecoder.decode(it.substringAfter('='), "UTF-8")
        }
        return Request(parts[0].uppercase(), path, query, headers, input)
    }

    /** Reads the request body (at most [max] bytes kept). */
    private fun readBody(req: Request, max: Int, keep: Boolean = true): ByteArray {
        val kept = java.io.ByteArrayOutputStream()
        var left = req.length
        val buf = ByteArray(64 * 1024)
        while (left > 0) {
            val n = req.body.read(buf, 0, minOf(buf.size.toLong(), left).toInt())
            if (n < 0) break
            if (keep && kept.size() + n <= max) kept.write(buf, 0, n)
            left -= n
        }
        return kept.toByteArray()
    }

    private fun send(out: OutputStream, code: Int, body: ByteArray, type: String = "application/json; charset=utf-8") {
        val reason = when (code) { 200 -> "OK"; 400 -> "Bad Request"; 403 -> "Forbidden"; 404 -> "Not Found"; else -> "Error" }
        out.write("HTTP/1.1 $code $reason\r\nContent-Type: $type\r\nContent-Length: ${body.size}\r\nConnection: close\r\n\r\n".toByteArray())
        out.write(body)
        out.flush()
    }

    private fun json(out: OutputStream, o: Any, code: Int = 200) = send(out, code, o.toString().toByteArray())

    private fun error(out: OutputStream, code: Int, msg: String) = json(out, JSONObject().put("error", msg), code)

    private val root get() = File(app.repository.library.value.root.ifEmpty { app.prefs.root.value })

    /** A path relative to the music folder, or null when it leaves it. */
    private fun resolve(rel: String?): File? {
        if (rel.isNullOrBlank() || rel.startsWith("/") || rel.split('/', '\\').any { it == ".." }) return null
        return File(root, rel)
    }

    private suspend fun handle(sock: Socket) {
        sock.soTimeout = 60_000
        val input = BufferedInputStream(sock.getInputStream())
        val out = sock.getOutputStream()
        val req = parse(input) ?: return
        if (req.headers["x-mediadrop-code"] != _status.value.code) {
            log("Refused a connection from ${sock.inetAddress.hostAddress}: wrong code")
            return error(out, 403, "wrong code")
        }
        _status.value = _status.value.copy(busy = true)
        when ("${req.method} ${req.path}") {
            "GET /hello" -> {
                log("PC connected (${sock.inetAddress.hostAddress})")
                json(out, JSONObject().put("app", "MediaDrop Music").put("device", Build.MODEL).put("root", root.path))
            }
            "GET /files" -> json(out, listFiles())
            "GET /file" -> {
                val f = resolve(req.query["path"])
                if (f == null || !f.isFile) return error(out, 404, "no such file")
                out.write("HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: ${f.length()}\r\nConnection: close\r\n\r\n".toByteArray())
                f.inputStream().use { it.copyTo(out) }
                out.flush()
                log("Sent to PC: ${req.query["path"]}")
            }
            "PUT /file" -> receive(req, out)
            "POST /deleted/ack" -> {
                val done = readBody(req, 4_000_000).toString(Charsets.UTF_8)
                    .lines().map { it.trim() }.filter { it.isNotEmpty() }.toSet()
                ackDeleted(done)
                json(out, JSONObject().put("ok", true))
            }
            "POST /done" -> {
                json(out, JSONObject().put("ok", true))
                log("Sync finished. Updating the library…")
                app.repository.rescan(app.prefs.root.value)
                log("Library up to date")
            }
            else -> error(out, 404, "unknown request")
        }
        _status.value = _status.value.copy(busy = false)
    }

    private fun listFiles(): JSONObject {
        val base = root
        val files = JSONArray()
        base.walkTopDown().onEnter { !it.name.startsWith(".") }.filter { it.isFile && it.extension.lowercase() in AUDIO }.forEach { f ->
            files.put(JSONObject().put("path", f.relativeTo(base).invariantSeparatorsPath).put("size", f.length()).put("mtime", f.lastModified()))
        }
        return JSONObject().put("files", files).put("deleted", JSONArray(readDeleted()))
    }

    private fun deletedLog() = app.getExternalFilesDir(null)?.let { File(it, TrackDeleter.DELETED_LOG) }

    private fun readDeleted(): List<String> =
        deletedLog()?.takeIf { it.exists() }?.readLines(Charsets.UTF_8)?.map { it.trim() }?.filter { it.isNotEmpty() }?.distinct().orEmpty()

    /** The PC has handled these deletions: drop them from the log (sync-phone.cmd shares it). */
    @Synchronized
    private fun ackDeleted(done: Set<String>) {
        val f = deletedLog() ?: return
        if (!f.exists()) return
        val left = f.readLines(Charsets.UTF_8).filter { it.isNotBlank() && it.trim() !in done }
        f.writeText(left.joinToString("") { "$it\n" }, Charsets.UTF_8)
    }

    private fun receive(req: Request, out: OutputStream) {
        val rel = req.query["path"]
        val target = resolve(rel)
        if (target == null || target.extension.lowercase() !in AUDIO) return error(out, 400, "bad path")
        if (target.exists() && target.length() == req.length) {
            readBody(req, Int.MAX_VALUE, keep = false)
            return json(out, JSONObject().put("ok", true).put("skipped", true))
        }
        val tmp = File(app.cacheDir, "sync-upload-${Thread.currentThread().id}.${target.extension}")
        try {
            tmp.outputStream().use { o ->
                var left = req.length
                val buf = ByteArray(64 * 1024)
                while (left > 0) {
                    val n = req.body.read(buf, 0, minOf(buf.size.toLong(), left).toInt())
                    if (n < 0) throw IllegalStateException("upload cut short")
                    o.write(buf, 0, n)
                    left -= n
                }
            }
            val saved = app.downloader.save(tmp, target.parentFile!!.path, target.name)
            log("Received: $rel")
            json(out, JSONObject().put("ok", true).put("path", File(saved).relativeTo(root).invariantSeparatorsPath))
        } catch (e: Exception) {
            log("Could not save $rel: ${e.message}")
            error(out, 500, e.message ?: "save failed")
        } finally {
            tmp.delete()
        }
    }

    companion object {
        private const val TAG = "SyncServer"
        const val PORT = 47680
        const val DISCOVERY_PORT = 47681
        val AUDIO = setOf("mp3", "m4a", "aac", "flac", "ogg", "opus", "wav", "wma")
    }
}
