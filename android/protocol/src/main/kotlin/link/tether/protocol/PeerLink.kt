package link.tether.protocol

import kotlinx.serialization.json.*
import java.io.Closeable
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketTimeoutException
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.Semaphore
import java.util.concurrent.SynchronousQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec
import kotlin.concurrent.thread

/**
 * Video-call contacts and call signaling between Tether Link installs: the Kotlin side of
 * core/src/vlink.rs, with the same messages (docs/VIDEO_DESIGN.md). Separate from the phone link:
 * its own port, its own contact list, its own messages. Media is not handled here.
 */
const val DEFAULT_PEER_PORT = 47111

data class PeerContact(val fp: ByteArray, val cert: ByteArray, val name: String, val addrs: List<String>, val verified: Boolean, val added: Long)

/** Where contacts and the call log are kept (the app keeps them in its own private files). */
interface PeerStore {
    fun contacts(): List<PeerContact>
    fun contact(fp: ByteArray): PeerContact? = contacts().firstOrNull { it.fp.contentEquals(fp) }
    /** Adds the contact, or updates its certificate and addresses keeping the name it has. */
    fun add(cert: ByteArray, name: String, addrs: List<String>, now: Long)
    fun setAddrs(fp: ByteArray, addrs: List<String>)
    fun rename(fp: ByteArray, name: String)
    fun setVerified(fp: ByteArray, yes: Boolean)
    fun remove(fp: ByteArray)
    fun log(fp: ByteArray, start: Long, end: Long, dir: String, kind: String, result: String)
}

object PeerPairing {
    private fun sha(vararg p: ByteArray) = MessageDigest.getInstance("SHA-256").run { p.forEach { update(it) }; digest() }
    fun proof(secret: ByteArray, label: String, a: ByteArray, b: ByteArray): ByteArray =
        Mac.getInstance("HmacSHA256").run { init(SecretKeySpec(secret, "HmacSHA256")); update(label.toByteArray()); update(a); update(b); doFinal() }
    fun commit(n: ByteArray) = sha("tl1-peer-commit".toByteArray(), n)
    /** [a] listened, [b] connected. */
    fun code(a: ByteArray, b: ByteArray, na: ByteArray, nb: ByteArray): String {
        val h = sha("tl1-peer-code".toByteArray(), a, b, na, nb)
        val v = ((h[0].toLong() and 0xff) shl 24) or ((h[1].toLong() and 0xff) shl 16) or ((h[2].toLong() and 0xff) shl 8) or (h[3].toLong() and 0xff)
        return "%06d".format(v % 1_000_000)
    }
    fun percent(s: String) = s.toByteArray().joinToString("") { b ->
        val c = b.toInt() and 0xff
        if (c.toChar().let { it in 'a'..'z' || it in 'A'..'Z' || it in '0'..'9' || it in "-._~" }) c.toChar().toString() else "%%%02X".format(c)
    }
    fun unpercent(s: String): String {
        val out = java.io.ByteArrayOutputStream()
        var i = 0
        while (i < s.length) {
            if (s[i] == '%' && i + 3 <= s.length) {
                val x = s.substring(i + 1, i + 3).toIntOrNull(16)
                if (x != null) { out.write(x); i += 3; continue }
            }
            out.write(s[i].toString().toByteArray()); i++
        }
        return out.toString("UTF-8")
    }
    fun cleanName(s: String?): String = (s ?: "").filter { !it.isISOControl() }.take(60).trim().ifEmpty { "Tether Link" }
    private val HOSTPORT = Regex("""^(\d{1,3}(\.\d{1,3}){3}|\[[0-9a-fA-F:.%a-z0-9]+]):\d{1,5}$""")
    fun cleanAddrs(v: List<String>) = v.filter { it.length < 80 && HOSTPORT.matches(it) }.take(8)
}

/** What a contact's pairing QR (or its copied link) says. */
class PeerQr(val fp: ByteArray, val secret: ByteArray, val name: String, val addrs: List<String>) {
    companion object {
        fun parse(t: String): PeerQr {
            val q = t.trim().removePrefix("tetherlink://peer?").takeIf { it != t.trim() } ?: throw ProtocolException("This is not a Tether Link contact code.")
            val kv = q.split('&').mapNotNull { p -> p.indexOf('=').takeIf { it > 0 }?.let { p.substring(0, it) to PeerPairing.unpercent(p.substring(it + 1)) } }.toMap()
            if (kv["v"] != "1") throw ProtocolException("This contact code needs a newer Tether Link.")
            return PeerQr(Crypto.unb64x32(kv["fp"] ?: ""), Crypto.unb64x32(kv["s"] ?: ""), PeerPairing.cleanName(kv["n"]),
                PeerPairing.cleanAddrs((kv["a"] ?: "").split(',')))
        }
    }
}

/**
 * A signaling server and the certificate it must show: `host:port/FINGERPRINT`, as it prints at
 * start (core/src/signal.rs, the same rules).
 */
data class SignalUrl(val host: String, val port: Int, val fp: ByteArray) {
    override fun equals(other: Any?) = other is SignalUrl && host == other.host && port == other.port && fp.contentEquals(other.fp)
    override fun hashCode() = host.hashCode() * 31 + port
    override fun toString() = "$host:$port/${Crypto.b64(fp)}"
    companion object {
        const val DEFAULT_PORT = 47300
        fun parse(text: String): SignalUrl {
            val t = text.trim().removePrefix("tls://").removePrefix("tetherlink-signal://")
            val i = t.lastIndexOf('/')
            if (i < 0) throw ProtocolException("The address must end with /, then the server's fingerprint (shown when it starts).")
            val fp = try { Crypto.unb64x32(t.substring(i + 1).trim()) } catch (_: Exception) { throw ProtocolException("The server's fingerprint after / is not valid.") }
            val addr = t.substring(0, i).trim()
            if (addr.isEmpty() || addr.any { it.isWhitespace() }) throw ProtocolException("The server address is empty.")
            val c = addr.lastIndexOf(':')
            val port = if (c > 0 && !addr.endsWith("]")) addr.substring(c + 1).toIntOrNull() else null
            return if (port != null && port in 1..65535) SignalUrl(addr.substring(0, c).trim('[', ']'), port, fp) else SignalUrl(addr.trim('[', ']'), DEFAULT_PORT, fp)
        }
    }
}

/** host:port on a local network: private, loopback, link-local or carrier-grade NAT (literal addresses only). */
fun isLocalAddr(a: String): Boolean {
    val host = a.substringBeforeLast(':').trim('[', ']')
    val literal = Regex("^[0-9]{1,3}([.][0-9]{1,3}){3}$").matches(host) || (host.contains(':') && Regex("^[0-9a-fA-F:.]+$").matches(host))
    if (!literal) return false
    val ip = try { java.net.InetAddress.getByName(host) } catch (_: Exception) { return false }
    val b = ip.address
    return ip.isSiteLocalAddress || ip.isLoopbackAddress || ip.isLinkLocalAddress ||
        (b.size == 4 && b[0] == 100.toByte() && (b[1].toInt() and 0xc0) == 64) ||
        (b.size == 16 && (b[0].toInt() and 0xfe) == 0xfc)
}

fun reasonWords(r: String) = when (r) {
    "declined" -> "Declined"; "busy" -> "Busy"; "no-answer" -> "No answer"; "hangup" -> "Call ended"; "offline" -> "Not online"
    "lost" -> "Connection lost"; "verify" -> "This call could not be verified, so it was ended."; "cancelled" -> "Cancelled"; else -> "Call ended"
}

class Peers(
    val key: DeviceKey,
    private val name: () -> String,
    val store: PeerStore,
    private val emit: (JsonObject) -> Unit,
    private val log: (String) -> Unit = { System.err.println(it) },
) : Closeable {
    private enum class Phase { SETUP, RINGING, CONNECTING, ACTIVE }
    private class Call(val peer: ByteArray, val outgoing: Boolean, var kind: String, var phase: Phase, var started: Started?, var chan: Channel?,
                       val since: Long, var answered: Long, val gen: Long)
    private class Window(val secret: ByteArray, val opened: Long, var wrong: Int = 0, var codeUsed: Boolean = false) {
        fun open() = wrong < 3 && System.currentTimeMillis() - opened < WINDOW_MS
    }
    private abstract inner class Link(val fp: ByteArray, val gen: Long) {
        abstract val viaSignal: Boolean
        abstract fun send(v: JsonObject): Boolean
        abstract fun close()
    }
    /** A direct, pinned TLS connection to a contact. */
    private inner class TlsLink(fp: ByteArray, val tls: TlsStream, val sock: Socket, gen: Long) : Link(fp, gen) {
        override val viaSignal = false
        private val out = LinkedBlockingQueue<JsonObject>(64)
        private val writer = thread(isDaemon = true, name = "tl-peer-w") {
            try { while (true) Frame.write(tls.output, out.take()) } catch (_: Exception) { close() }
        }
        override fun send(v: JsonObject) = out.offer(v)
        override fun close() { try { sock.close() } catch (_: Exception) {}; writer.interrupt() }
    }
    /** Through the signaling server: only call setup, never this device's addresses or keep-alives. */
    private inner class ServerLink(fp: ByteArray, gen: Long, val conn: SignalConn) : Link(fp, gen) {
        override val viaSignal = true
        override fun send(v: JsonObject): Boolean =
            if (v.type !in RELAYED) true else conn.send(buildJsonObject { put("t", "sig.to"); put("to", b64(fp)); put("m", v) })
        override fun close() {}
    }
    private inner class SignalConn(val sock: Socket, val tls: TlsStream) {
        private val out = LinkedBlockingQueue<JsonObject>(128)
        private val writer = thread(isDaemon = true, name = "tl-signal-w") {
            try { while (true) Frame.write(tls.output, out.take()) } catch (_: Exception) { close() }
        }
        fun send(v: JsonObject) = out.offer(v)
        fun close() { try { sock.close() } catch (_: Exception) {}; writer.interrupt() }
    }

    private val me = key.fingerprint
    private val lock = Any()
    private var window: Window? = null
    private val codeAnswer = SynchronousQueue<Boolean>()
    @Volatile private var waitingForCode = false
    private val links = ConcurrentHashMap<String, Link>()
    private val calls = HashMap<String, Call>() // by b64 room, guarded by lock
    private val replay = Replay()
    private val slots = Semaphore(16)
    private val gen = AtomicLong()
    private val timers = Executors.newSingleThreadScheduledExecutor { r -> Thread(r, "tl-peer-timer").apply { isDaemon = true } }
    @Volatile private var server: ServerSocket? = null

    /** Where this device can be reached directly; told to contacts. */
    @Volatile var addrs: List<String> = emptyList()
    /** A phone call holds the user: new calls hear "busy". */
    @Volatile var busyElsewhere = false
    @Volatile var logUnknown = true
    @Volatile var ringForMs = 45_000L
    /** Dial contacts only at local-network addresses. */
    @Volatile var lanOnly = false
    /** Tests only: never dial a contact directly, always use the signaling server. */
    @Volatile var signalOnly = false
    @Volatile private var signal: SignalConn? = null
    @Volatile private var signalUrl: SignalUrl? = null
    private var signalThread: Thread? = null
    @Volatile private var signalStatus: JsonObject = buildJsonObject { put("state", "off") }
    private val asks = ConcurrentHashMap<String, LinkedBlockingQueue<Boolean>>()

    private fun b64(b: ByteArray) = Crypto.b64(b)
    private fun ev(t: String, vararg kv: Pair<String, Any?>) = emit(buildJsonObject {
        put("t", t)
        for ((k, v) in kv) when (v) {
            null -> put(k, JsonNull); is String -> put(k, v); is Boolean -> put(k, v); is Number -> put(k, v)
            is JsonElement -> put(k, v); else -> put(k, v.toString())
        }
    })
    private fun certOf(fp: ByteArray) = store.contact(fp)?.cert
    private fun nameOf(fp: ByteArray) = store.contact(fp)?.name ?: "Unknown"
    private fun addrsJson() = JsonArray(addrs.map { JsonPrimitive(it) })

    // ---- contacts ----
    fun contacts(): JsonArray = JsonArray(store.contacts().map { c ->
        buildJsonObject {
            put("fp", b64(c.fp)); put("name", c.name); put("short", VideoCrypto.shortFp(c.fp)); put("safety", VideoCrypto.safetyNumber(me, c.fp))
            put("verified", c.verified); put("added", c.added); put("linked", links.containsKey(b64(c.fp)))
        }
    })
    fun rename(fp: ByteArray, n: String) { store.rename(fp, PeerPairing.cleanName(n)); ev("vcontacts") }
    fun setVerified(fp: ByteArray, yes: Boolean) { store.setVerified(fp, yes); ev("vcontacts") }
    fun remove(fp: ByteArray) {
        val rooms = synchronized(lock) { calls.filterValues { it.peer.contentEquals(fp) }.keys.toList() }
        rooms.forEach { end(it, "hangup", true) }
        links.remove(b64(fp))?.close()
        store.remove(fp); ev("vcontacts")
    }

    // ---- pairing ----
    fun openPairing(): String {
        val w = Window(Crypto.random32(), System.currentTimeMillis())
        synchronized(lock) { window = w }
        return "tetherlink://peer?v=1&fp=${b64(me)}&s=${b64(w.secret)}&n=${PeerPairing.percent(name())}&a=${PeerPairing.percent(addrs.joinToString(","))}"
    }
    fun closePairing() { synchronized(lock) { window = null }; if (waitingForCode) codeAnswer.offer(false) }
    fun pairingOpen() = synchronized(lock) { window?.open() == true }
    fun answerCode(yes: Boolean) { codeAnswer.offer(yes) }
    private fun added(cert: ByteArray, n: String, a: List<String>) {
        store.add(cert, n, a, System.currentTimeMillis())
        ev("vpair.done", "name" to n, "fp" to b64(Crypto.fingerprint(cert))); ev("vcontacts")
    }
    private fun askUser(n: String, code: String): Boolean {
        codeAnswer.poll()
        waitingForCode = true
        ev("vpair.code", "name" to n, "code" to code)
        return try { codeAnswer.poll(WINDOW_MS, TimeUnit.MILLISECONDS) == true } finally { waitingForCode = false }
    }
    private fun read(t: TlsStream) = Frame.read(t.input, PRE_AUTH)

    private fun pairIn(first: JsonObject, cert: ByteArray, s: TlsStream) {
        val them = Crypto.fingerprint(cert)
        val n = PeerPairing.cleanName(first.str("name"))
        val a = PeerPairing.cleanAddrs(first.strings("addrs"))
        when (first.type) {
            "peer.who" -> Frame.write(s.output, buildJsonObject { put("t", "peer.who"); if (pairingOpen()) put("name", name()) else put("name", JsonNull) })
            "peer.pair.qr" -> {
                val got = Crypto.unb64x32(first.str("proof"))
                val secret = synchronized(lock) {
                    val w = window?.takeIf { it.open() } ?: return@synchronized null
                    if (Crypto.same(PeerPairing.proof(w.secret, "tl1-peer-b", me, them), got)) { window = null; w.secret } else { w.wrong++; null }
                }
                if (secret == null) { Frame.write(s.output, buildJsonObject { put("t", "peer.pair.failed") }); throw ProtocolException("wrong or expired contact pairing proof") }
                added(cert, n, a)
                Frame.write(s.output, buildJsonObject { put("t", "peer.pair.ok"); put("name", name()); put("addrs", addrsJson()); put("proof", b64(PeerPairing.proof(secret, "tl1-peer-a", me, them))) })
            }
            "peer.pair.code" -> {
                val commit = Crypto.unb64x32(first.str("commit"))
                val ok = synchronized(lock) { window?.takeIf { it.open() && !it.codeUsed }?.also { it.codeUsed = true } != null }
                if (!ok) { Frame.write(s.output, buildJsonObject { put("t", "peer.pair.failed") }); throw ProtocolException("contact pairing is not open") }
                val na = Crypto.random32()
                Frame.write(s.output, buildJsonObject { put("t", "peer.pair.nonce"); put("name", name()); put("nonce", b64(na)); put("addrs", addrsJson()) })
                val reveal = read(s)
                val nb = Crypto.unb64x32(reveal.str("nonce"))
                if (reveal.type != "peer.pair.reveal" || !Crypto.same(PeerPairing.commit(nb), commit)) throw ProtocolException("the other device broke its commitment")
                val both = askUser(n, PeerPairing.code(me, them, na, nb)) && run {
                    Frame.write(s.output, buildJsonObject { put("t", "peer.pair.confirm") })
                    read(s).type == "peer.pair.confirm"
                }
                synchronized(lock) { window = null }
                if (!both) { ev("vpair.ended"); throw ProtocolException("the codes did not match") }
                added(cert, n, a)
                Frame.write(s.output, buildJsonObject { put("t", "peer.pair.done") })
            }
            else -> throw ProtocolException("unknown pairing message")
        }
    }

    private fun dial(addr: String, pin: ByteArray?): Triple<TlsStream, Socket, ByteArray> {
        val i = addr.lastIndexOf(':')
        val sock = Socket()
        sock.connect(InetSocketAddress(addr.substring(0, i).trim('[', ']'), addr.substring(i + 1).toInt()), 4000)
        sock.tcpNoDelay = true
        sock.soTimeout = STEP_MS
        val t = TlsStream(sock.getInputStream(), sock.getOutputStream(), key, pin)
        try { t.handshake() } catch (e: Exception) { sock.close(); throw e }
        return Triple(t, sock, t.peerCert)
    }
    /** The device at [addr]'s name; answered only while its contact pairing is open. */
    fun who(addr: String): String? = try {
        val (t, s, _) = dial(addr, null)
        s.use {
            Frame.write(t.output, buildJsonObject { put("t", "peer.who"); put("name", name()) })
            s.soTimeout = 3000
            (read(t)["name"] as? JsonPrimitive)?.contentOrNull?.let { PeerPairing.cleanName(it) }
        }
    } catch (_: Exception) { null }

    /** Adds a contact from its QR text. Returns its name. */
    fun pairQr(text: String): String {
        val q = PeerQr.parse(text)
        var last: Exception = ProtocolException("The other device did not answer. Check that it is on the same network and showing its code.")
        for (a in q.addrs) {
            val (t, s, cert) = try { dial(a, q.fp) } catch (e: Exception) { last = e; continue }
            s.use {
                Frame.write(t.output, buildJsonObject { put("t", "peer.pair.qr"); put("name", name()); put("addrs", addrsJson()); put("proof", b64(PeerPairing.proof(q.secret, "tl1-peer-b", q.fp, me))) })
                val r = read(t)
                if (r.type != "peer.pair.ok" || !Crypto.same(Crypto.unb64x32(r.str("proof")), PeerPairing.proof(q.secret, "tl1-peer-a", q.fp, me)))
                    throw ProtocolException("The other device refused. Ask it to show a new code.")
                val n = PeerPairing.cleanName(r.str("name"))
                added(cert, n, PeerPairing.cleanAddrs(r.strings("addrs")).ifEmpty { q.addrs })
                return n
            }
        }
        throw last
    }
    /** Adds a contact by comparing six digits; [addr] is the other device's host:port. */
    fun pairCodeWith(addr: String): String {
        val (t, s, cert) = try { dial(addr, null) } catch (e: java.net.ConnectException) {
            throw ProtocolException("Nothing answers at that address. Check it, and that Add contact is open on the other device.")
        } catch (e: java.net.SocketTimeoutException) {
            throw ProtocolException("The other device did not answer. Check that it is on the same network.")
        } catch (e: java.net.UnknownHostException) { throw ProtocolException("That address is not valid.") }
        s.use {
            val them = Crypto.fingerprint(cert)
            val nb = Crypto.random32()
            Frame.write(t.output, buildJsonObject { put("t", "peer.pair.code"); put("name", name()); put("commit", b64(PeerPairing.commit(nb))); put("addrs", addrsJson()) })
            val r = read(t)
            if (r.type != "peer.pair.nonce") throw ProtocolException("Contact pairing is not open on the other device.")
            val na = Crypto.unb64x32(r.str("nonce"))
            val n = PeerPairing.cleanName(r.str("name"))
            Frame.write(t.output, buildJsonObject { put("t", "peer.pair.reveal"); put("nonce", b64(nb)) })
            if (!askUser(n, PeerPairing.code(them, me, na, nb))) { ev("vpair.ended"); throw ProtocolException("Cancelled") }
            Frame.write(t.output, buildJsonObject { put("t", "peer.pair.confirm") })
            s.soTimeout = WINDOW_MS.toInt()
            if (read(t).type != "peer.pair.confirm") throw ProtocolException("The other device did not confirm.")
            if (read(t).type != "peer.pair.done") throw ProtocolException("Pairing did not finish.")
            added(cert, n, (PeerPairing.cleanAddrs(r.strings("addrs")) + addr).take(8))
            return n
        }
    }

    // ---- connections ----
    /** Accepts contacts on [port] until closed. Throws when the port cannot be used. */
    fun listen(port: Int) {
        val ss = ServerSocket().apply { reuseAddress = true; bind(InetSocketAddress(port)) }
        server = ss
        thread(isDaemon = true, name = "tl-peer-listen") {
            while (!ss.isClosed) {
                val s = try { ss.accept() } catch (_: Exception) { break }
                thread(isDaemon = true, name = "tl-peer-in") { try { serve(s) } catch (_: Exception) {} }
            }
        }
    }
    val port get() = server?.localPort ?: 0
    override fun close() { server?.close(); links.values.forEach { it.close() }; timers.shutdownNow() }

    fun serve(sock: Socket) {
        if (!slots.tryAcquire()) { sock.close(); return }
        var linked = false
        try {
            sock.tcpNoDelay = true
            sock.soTimeout = STEP_MS
            val t = TlsStream(sock.getInputStream(), sock.getOutputStream(), key, null, server = true)
            t.handshake()
            val cert = t.peerCert
            val fp = Crypto.fingerprint(cert)
            val first = read(t)
            if (first.type.startsWith("peer.pair.") || first.type == "peer.who") { pairIn(first, cert, t); return }
            // A stranger, or a known key with another certificate: never a call.
            val known = certOf(fp)
            if (known == null || !known.contentEquals(cert)) {
                if (logUnknown) log("video: unknown caller, ignored")
                ev("vcall.unknown"); return
            }
            slots.release(); linked = true
            link(fp, t, sock, first)
        } finally {
            if (!linked) slots.release()
            if (!linked) try { sock.close() } catch (_: Exception) {}
        }
    }
    /**
     * Makes sure there is a connection to this contact: directly to its last known addresses (all
     * at once), else through the signaling server when one is set and the contact is on it.
     */
    fun connect(fp: ByteArray) {
        val k = b64(fp)
        if (links.containsKey(k)) return
        val c = store.contact(fp) ?: throw ProtocolException("not a contact")
        val conn = signal
        val addrs = c.addrs.filter { !lanOnly || isLocalAddr(it) }
        if (!signalOnly && addrs.isNotEmpty()) {
            val got = LinkedBlockingQueue<Any>()
            val left = AtomicInteger(addrs.size)
            val taken = AtomicBoolean(false)
            for (a in addrs) thread(isDaemon = true, name = "tl-peer-dial") {
                try {
                    val (t, s, cert) = dial(a, fp)
                    if (cert.contentEquals(c.cert) && taken.compareAndSet(false, true)) got.add(t to s) else s.close()
                } catch (_: Exception) {}
                if (left.decrementAndGet() == 0) got.add(Unit)
            }
            // With a server to fall back on, do not wait long for addresses that lead nowhere.
            val r = got.poll(if (conn != null) 3000 else 8000, TimeUnit.MILLISECONDS)
            taken.set(true) // a dial that finishes later closes its connection
            @Suppress("UNCHECKED_CAST")
            (r as? Pair<TlsStream, Socket>)?.let { (t, s) ->
                val ready = SynchronousQueue<Unit>()
                thread(isDaemon = true, name = "tl-peer-link") { try { link(fp, t, s, null, ready) } catch (_: Exception) {} }
                ready.poll(5, TimeUnit.SECONDS)
                return
            }
        }
        if (conn != null) {
            val q = LinkedBlockingQueue<Boolean>()
            asks[k] = q
            if (conn.send(buildJsonObject { put("t", "sig.ask"); put("fp", k) }) && q.poll(5, TimeUnit.SECONDS) == true) {
                viaServer(fp, conn)
                return
            }
        }
        throw ProtocolException("offline")
    }

    // ---- the signaling server ----
    /** Uses this signaling server from now on (null: none); keeps a connection and reconnects. */
    @Synchronized fun setSignal(url: SignalUrl?) {
        if (url == signalUrl) return
        signalUrl = url
        signalThread?.interrupt()
        signal?.close()
        signalDown()
        if (url == null) { signalState("off", null); return }
        signalThread = thread(isDaemon = true, name = "tl-signal") {
            var wait = 2000L
            while (signalUrl == url) {
                signalState("connecting", null)
                var replaced = false
                try {
                    val (t, s) = signalDial(key, url)
                    wait = 2000L
                    signalState("connected", "Signaling server reachable")
                    replaced = signalSession(t, s)
                } catch (e: Exception) {
                    if (signalUrl == url) signalState("error", e.message ?: "The signaling server could not be reached.")
                } finally { signalDown() }
                if (signalUrl != url) break
                if (replaced) signalState("error", "Another copy of Tether Link with the same identity uses this signaling server.")
                try { Thread.sleep(if (replaced) 300_000 else wait) } catch (_: InterruptedException) { break }
                wait = minOf(wait * 2, 60_000L)
            }
        }
    }
    /** `state` off, connecting, connected or error, and `words`. */
    fun signalState(): JsonObject = signalStatus
    private fun signalState(state: String, words: String?) {
        signalStatus = buildJsonObject { put("state", state); words?.let { put("words", it) } }
        emit(JsonObject(signalStatus + ("t" to JsonPrimitive("vsignal"))))
    }
    /** The server is gone: so are the links through it, and calls still being set up over them. */
    private fun signalDown() {
        signal = null
        asks.values.forEach { it.offer(false) }
        asks.clear()
        val gone = links.entries.filter { it.value.viaSignal }.mapNotNull { e -> if (links.remove(e.key, e.value)) e.value.fp else null }
        if (gone.isEmpty()) return
        ev("vcontacts")
        val rooms = synchronized(lock) { calls.filterValues { c -> gone.any { it.contentEquals(c.peer) } && c.phase != Phase.ACTIVE }.keys.toList() }
        rooms.forEach { end(it, "lost", false) }
    }
    private fun viaServer(fp: ByteArray, conn: SignalConn) {
        if (links.putIfAbsent(b64(fp), ServerLink(fp, gen.incrementAndGet(), conn)) == null) ev("vcontacts")
    }
    /** Reads from the server until it goes away; true when another copy with our key replaced us. */
    private fun signalSession(t: TlsStream, s: Socket): Boolean {
        val conn = SignalConn(s, t)
        signal = conn
        try {
            s.soTimeout = 20_000
            var last = System.currentTimeMillis()
            while (true) {
                val v = try { Frame.read(t.input, SIGNAL_MAX) } catch (e: SocketTimeoutException) {
                    if (System.currentTimeMillis() - last > 60_000) throw ProtocolException("The signaling server stopped answering.")
                    conn.send(buildJsonObject { put("t", "ping") }); continue
                }
                last = System.currentTimeMillis()
                when (v.type) {
                    "sig.from" -> {
                        val fp = try { Crypto.unb64x32(v.str("from")) } catch (_: Exception) { continue }
                        val m = v["m"] as? JsonObject ?: continue
                        if (m.type !in RELAYED) continue
                        if (certOf(fp) == null) {
                            if (logUnknown) log("video: unknown caller through the signaling server, ignored")
                            ev("vcall.unknown"); continue
                        }
                        viaServer(fp, conn)
                        handle(fp, m)
                    }
                    "sig.here" -> asks.remove(v.str("fp"))?.offer((v["on"] as? JsonPrimitive)?.booleanOrNull == true)
                    "sig.gone" -> {
                        val k = v.str("to")
                        val l = links[k]
                        if (l != null && l.viaSignal && links.remove(k, l)) {
                            val rooms = synchronized(lock) { calls.filterValues { it.peer.contentEquals(l.fp) && it.phase != Phase.ACTIVE }.keys.toList() }
                            rooms.forEach { end(it, "offline", false) }
                        }
                    }
                    "sig.refused" -> log("video: the signaling server refused a message: ${v.str("why")}")
                    "sig.replaced" -> return true
                }
            }
        } finally { conn.close() }
    }
    private fun link(fp: ByteArray, t: TlsStream, sock: Socket, first: JsonObject?, ready: SynchronousQueue<Unit>? = null) {
        val k = b64(fp)
        val l = TlsLink(fp, t, sock, gen.incrementAndGet())
        links.put(k, l)?.close()
        l.send(buildJsonObject { put("t", "peer.hello"); put("v", 1); put("addrs", addrsJson()) })
        ready?.offer(Unit, 1, TimeUnit.SECONDS)
        ev("vcontacts")
        try {
            first?.let { handle(fp, it) }
            sock.soTimeout = 20_000
            var last = System.currentTimeMillis()
            while (true) {
                val v = try { Frame.read(t.input, FRAME) } catch (e: SocketTimeoutException) {
                    val idle = synchronized(lock) { calls.values.none { it.peer.contentEquals(fp) } }
                    val quiet = System.currentTimeMillis() - last
                    if (quiet > 60_000 || (idle && quiet > IDLE_MS)) throw ProtocolException("idle")
                    l.send(buildJsonObject { put("t", "ping") }); continue
                }
                last = System.currentTimeMillis()
                if (v.type == "ping") l.send(buildJsonObject { put("t", "pong") })
                handle(fp, v)
            }
        } finally {
            l.close()
            if (links.remove(k, l)) {
                ev("vcontacts")
                // A call still being set up cannot go on without signaling; an active call keeps its media.
                val gone = synchronized(lock) { calls.filterValues { it.peer.contentEquals(fp) && it.phase != Phase.ACTIVE }.keys.toList() }
                gone.forEach { end(it, "lost", false) }
            }
        }
    }
    private fun sendRaw(fp: ByteArray, v: JsonObject) = links[b64(fp)]?.send(v) == true
    private fun sendBody(room: String, body: JsonObject): Boolean {
        val (fp, env) = synchronized(lock) {
            val c = calls[room] ?: return false
            val ch = c.chan ?: return false
            c.peer to ch.seal(body)
        }
        return sendRaw(fp, env)
    }

    // ---- calls ----
    private fun busy() = busyElsewhere || synchronized(lock) { calls.values.any { it.chan != null && it.phase != Phase.SETUP } }
    /** Starts a call; [kind] is "video" or "audio". Returns the room id. Blocks while connecting. */
    fun call(fp: ByteArray, kind: String): String {
        if (certOf(fp) == null) throw ProtocolException("not a contact")
        if (busy()) throw ProtocolException("You are already in a call.")
        val k = if (kind == "audio") "audio" else "video"
        val roomB = VideoCrypto.random(16)
        val room = b64(roomB)
        val g = gen.incrementAndGet()
        synchronized(lock) { calls[room] = Call(fp, true, k, Phase.SETUP, null, null, System.currentTimeMillis(), 0, g) }
        ev("vcall.progress", "room" to room, "fp" to b64(fp), "name" to nameOf(fp), "state" to "connecting", "outgoing" to true, "kind" to k)
        try { connect(fp) } catch (e: Exception) { end(room, "offline", false); throw ProtocolException("not online") }
        val st = Started.start(key, fp, roomB)
        val there = synchronized(lock) { calls[room]?.also { it.started = st } != null }
        if (!there) throw ProtocolException("cancelled")
        sendRaw(fp, st.hello)
        timers.schedule({
            val waiting = synchronized(lock) { calls[room]?.let { it.gen == g && (it.phase == Phase.SETUP || it.phase == Phase.RINGING) } == true }
            if (waiting) end(room, "no-answer", true)
        }, ringForMs, TimeUnit.MILLISECONDS)
        return room
    }
    fun accept(room: String, audioOnly: Boolean): Boolean {
        val ok = synchronized(lock) {
            calls[room]?.takeIf { !it.outgoing && it.phase == Phase.RINGING }?.also { it.phase = Phase.CONNECTING; it.answered = System.currentTimeMillis() } != null
        }
        return ok && sendBody(room, buildJsonObject { put("t", "video.accept"); put("audioOnly", audioOnly) })
    }
    fun decline(room: String) = end(room, "declined", true)
    fun hangup(room: String) = end(room, "hangup", true)
    /** The engine made our offer (caller) or answer (callee): binds its DTLS fingerprint and sends it. */
    fun sendSdp(room: String, sdp: String) {
        val body = synchronized(lock) {
            val c = calls[room] ?: throw ProtocolException("no such call")
            val ch = c.chan ?: throw ProtocolException("not connected")
            val role = if (c.outgoing) 0 else 1
            buildJsonObject { put("t", if (c.outgoing) "video.offer" else "video.answer"); put("sdp", sdp); put("bind", ch.bind(key, role, sdp)) }
        }
        if (!sendBody(room, body)) throw ProtocolException("connection lost")
    }
    /** Camera, microphone and sharing state ("video.state", "video.share") and trickled candidates ("video.ice"). */
    fun sendExtra(room: String, body: JsonObject): Boolean =
        body.type in setOf("video.ice", "video.state", "video.share") && sendBody(room, body)
    fun mediaUp(room: String) = synchronized(lock) {
        calls[room]?.let { if (it.phase == Phase.CONNECTING) { it.phase = Phase.ACTIVE; if (it.answered == 0L) it.answered = System.currentTimeMillis() } }
    }
    fun activeRooms() = synchronized(lock) { calls.keys.toList() }
    private fun end(room: String, reason: String, tell: Boolean) {
        if (tell) sendBody(room, buildJsonObject { put("t", when (reason) { "declined" -> "video.decline"; "busy" -> "video.busy"; else -> "video.hangup" }); put("reason", reason) })
        val c = synchronized(lock) { calls.remove(room) } ?: return
        val now = System.currentTimeMillis()
        store.log(c.peer, c.since, now, if (c.outgoing) "out" else "in", c.kind, if (c.answered > 0) "answered" else reason)
        ev("vcall.ended", "room" to room, "fp" to b64(c.peer), "reason" to reason, "words" to reasonWords(reason), "secs" to if (c.answered > 0) (now - c.answered) / 1000 else 0L)
    }
    private fun refuse(room: String, why: Refused) {
        log("video: refused a call message: ${why.words}")
        if (why == Refused.BAD_SIGNATURE || why == Refused.FINGERPRINT_MISMATCH || why == Refused.NOT_FOR_ME) end(room, "verify", true)
    }

    /** One message from a connected contact. Public for tests. */
    fun handle(fp: ByteArray, v: JsonObject) {
        when (v.type) {
            "peer.hello" -> PeerPairing.cleanAddrs(v.strings("addrs")).takeIf { it.isNotEmpty() }?.let { store.setAddrs(fp, it) }
            "vc.hello" -> {
                val cert = certOf(fp) ?: return
                val (ch, reply) = try { VideoHandshake.accept(key, v, cert, replay) } catch (e: Exception) { log("video: refused a call from a contact: ${e.message}"); return }
                val room = b64(ch.room)
                synchronized(lock) {
                    if (calls.containsKey(room)) return
                    calls[room] = Call(fp, false, "video", Phase.SETUP, null, ch, System.currentTimeMillis(), 0, gen.incrementAndGet())
                }
                sendRaw(fp, reply)
            }
            "vc.hello2" -> {
                val room = v.str("room")
                val cert = certOf(fp) ?: return
                val st = synchronized(lock) { calls[room]?.takeIf { it.peer.contentEquals(fp) }?.let { c -> c.started.also { c.started = null } } } ?: return
                try {
                    val ch = st.finish(v, cert, replay)
                    val kind = synchronized(lock) { val c = calls[room] ?: return; c.chan = ch; c.phase = Phase.RINGING; c.kind }
                    sendBody(room, buildJsonObject { put("t", "video.ring"); put("kind", kind); put("name", name()) })
                    ev("vcall.progress", "room" to room, "fp" to b64(fp), "name" to nameOf(fp), "state" to "ringing", "outgoing" to true, "kind" to kind)
                } catch (e: RefusedException) { refuse(room, e.why); end(room, "verify", false) }
            }
            "vc.env" -> {
                val room = v.str("room")
                val body = try {
                    synchronized(lock) { calls[room]?.takeIf { it.peer.contentEquals(fp) }?.chan ?: return }.open(v)
                } catch (e: RefusedException) { refuse(room, e.why); return }
                body(fp, room, body)
            }
        }
    }
    private fun body(fp: ByteArray, room: String, b: JsonObject) {
        val n = nameOf(fp)
        when (b.type) {
            "video.ring" -> {
                val kind = if (b.str("kind") == "audio") "audio" else "video"
                val busy = busyElsewhere || synchronized(lock) { calls.any { (k, c) -> k != room && c.chan != null && c.phase != Phase.SETUP } }
                if (busy) { end(room, "busy", true); return }
                synchronized(lock) { calls[room]?.let { it.phase = Phase.RINGING; it.kind = kind } }
                ev("vcall.incoming", "room" to room, "fp" to b64(fp), "name" to n, "kind" to kind)
            }
            "video.accept" -> {
                val ok = synchronized(lock) { calls[room]?.takeIf { it.outgoing && it.phase == Phase.RINGING }?.also { it.phase = Phase.CONNECTING; it.answered = System.currentTimeMillis() } != null }
                if (ok) ev("vcall.accepted", "room" to room, "fp" to b64(fp), "name" to n, "audioOnly" to ((b["audioOnly"] as? JsonPrimitive)?.booleanOrNull == true))
            }
            "video.decline", "video.busy", "video.hangup" -> {
                val r = when (b.type) { "video.decline" -> "declined"; "video.busy" -> "busy"; else -> "hangup" }
                end(room, if (b.str("reason") == "verify") "verify" else r, false)
            }
            "video.offer", "video.answer" -> {
                val cert = certOf(fp) ?: return
                val sdp = b.str("sdp")
                val role = if (b.type == "video.offer") 0 else 1
                val ch = synchronized(lock) {
                    val c = calls[room] ?: return
                    // Offers come from the caller, answers from the callee, and only after the answer to the ring.
                    if ((role == 0) == c.outgoing || c.phase != Phase.CONNECTING) return
                    c.chan ?: return
                }
                try {
                    ch.checkBind(cert, role, sdp, b["bind"] as? JsonObject ?: JsonObject(emptyMap()), replay)
                    ev(if (role == 0) "vcall.offer" else "vcall.answer", "room" to room, "sdp" to sdp)
                } catch (e: Exception) { log("video: refused the ${b.type}: ${e.message}"); end(room, "verify", true) }
            }
            "video.ice", "video.state", "video.share" -> emit(JsonObject(b + ("t" to JsonPrimitive("vcall." + b.type.removePrefix("video."))) + ("room" to JsonPrimitive(room))))
        }
    }

    companion object {
        /** Only call setup goes through a signaling server. */
        val RELAYED = setOf("vc.hello", "vc.hello2", "vc.env")
        const val SIGNAL_MAX = 64 * 1024

        /** Opens a pinned TLS connection to a signaling server as [key]; errors in plain words. */
        fun signalDial(key: DeviceKey, url: SignalUrl): Pair<TlsStream, Socket> {
            val to = InetSocketAddress(url.host, url.port)
            if (to.isUnresolved) throw ProtocolException("The signaling server's name was not found.")
            val sock = Socket()
            try {
                sock.connect(to, 5000)
            } catch (e: java.net.ConnectException) { sock.close(); throw ProtocolException("The signaling server could not be reached: nothing answers at that address and port.")
            } catch (e: Exception) { sock.close(); throw ProtocolException("The signaling server could not be reached from this network.") }
            sock.tcpNoDelay = true
            sock.soTimeout = STEP_MS
            val t = TlsStream(sock.getInputStream(), sock.getOutputStream(), key, url.fp)
            try { t.handshake() } catch (e: Exception) {
                sock.close()
                throw ProtocolException(if ((e.message ?: "").contains("ertificate")) "The signaling server showed a different certificate than its fingerprint says." else "The secure connection to the signaling server failed.")
            }
            return t to sock
        }
        /** For the Settings test button: connects, pings, and returns the time it took. */
        fun probeSignal(key: DeviceKey, url: SignalUrl): Long {
            val t0 = System.currentTimeMillis()
            val (t, s) = signalDial(key, url)
            s.use {
                Frame.write(t.output, buildJsonObject { put("t", "ping") })
                s.soTimeout = 5000
                if (Frame.read(t.input, SIGNAL_MAX).type != "pong") throw ProtocolException("That is not a Tether Link signaling server.")
            }
            return System.currentTimeMillis() - t0
        }

        const val STEP_MS = 10_000
        const val PRE_AUTH = 16 * 1024
        const val FRAME = 128 * 1024
        const val WINDOW_MS = 300_000L
        const val IDLE_MS = 60_000L
    }
}
