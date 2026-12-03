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

/** Why a device without frame encryption leaves or cannot join a call through a group-call server. */
const val SFU_WORDS = "This device cannot join calls through a group-call server; a computer or an up-to-date phone can."
fun reasonWords(r: String) = when (r) {
    "declined" -> "Declined"; "busy" -> "Busy"; "no-answer" -> "No answer"; "hangup" -> "Call ended"; "offline" -> "Not online"
    "lost" -> "Connection lost"; "verify" -> "This call could not be verified, so it was ended."; "cancelled" -> "Cancelled"
    "removed" -> "The host removed you from the call."; "ended" -> "The host ended the call for everyone."
    "sfu" -> "The host moved the call to a group-call server. $SFU_WORDS"; else -> "Call ended"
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
                       val since: Long, var answered: Long, val gen: Long, var conf: ByteArray? = null, var confMode: ConfMode = ConfMode.MESH)
    /** This device joining someone's group call with a link, until it is let in. */
    private class Joining(val invite: Invite, val room: ByteArray, val key: ByteArray, var hostCert: ByteArray? = null, var restoreSignal: Any? = NONE)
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
    /** The group call this device is in (one at a time), guarded by lock. */
    private var conf: Conf? = null
    /** Set by the app when it can encrypt each frame end to end (libwebrtc's FrameCryptor): then
     *  this device joins calls through a group-call server. Off in the JVM tests by default. */
    @Volatile var sfuCapable = false
    /** Our join token for the group-call server, from the host. */
    @Volatile private var sfuToken: String? = null
    /** The open connection to the group-call server, with who sits where (fingerprint → seat). */
    private class SfuConn(val gen: Long, val sock: Socket, val t: TlsStream) {
        @Volatile var seats: Map<String, Int> = emptyMap()
        /** The host was seen on the server; when its seat went empty (0: it has one). */
        @Volatile var hostSeen = false
        @Volatile var hostGoneAt = 0L
        @Synchronized fun send(v: JsonObject) = runCatching { Frame.write(t.output, v) }.isSuccess
        fun close() { runCatching { send(buildJsonObject { put("t", "sfu.leave") }) }; runCatching { sock.close() } }
    }
    @Volatile private var sfu: SfuConn? = null
    private var joining: Joining? = null
    /** The signaling server to go back to when a group call joined with a link ends (NONE: nothing to do). */
    private var signalRestore: Any? = NONE

    private fun b64(b: ByteArray) = Crypto.b64(b)
    private fun ev(t: String, vararg kv: Pair<String, Any?>) = emit(buildJsonObject {
        put("t", t)
        for ((k, v) in kv) when (v) {
            null -> put(k, JsonNull); is String -> put(k, v); is Boolean -> put(k, v); is Number -> put(k, v)
            is JsonElement -> put(k, v); else -> put(k, v.toString())
        }
    })
    /** A contact's certificate, or one the current group call vouches for. */
    private fun certOf(fp: ByteArray): ByteArray? = store.contact(fp)?.cert ?: synchronized(lock) {
        conf?.certOf(fp) ?: joining?.takeIf { it.invite.host.contentEquals(fp) }?.hostCert
    }
    private fun isContact(fp: ByteArray) = store.contact(fp) != null
    private fun nameOf(fp: ByteArray): String = store.contact(fp)?.name ?: synchronized(lock) {
        conf?.member(fp)?.name ?: conf?.waiting?.firstOrNull { it.fp.contentEquals(fp) }?.name
            ?: if (joining?.invite?.host?.contentEquals(fp) == true) "Host" else null
    } ?: "Unknown"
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
            // A guest with an invite to the group call this device hosts.
            if (first.type == "vc.knock" && knockPlausible(first, fp)) { slots.release(); linked = true; link(fp, t, sock, first); return }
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
        // At once, so the server counts us as here without waiting.
        conn.send(buildJsonObject { put("t", "ping") })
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
                        val knock = (m.type == "vc.knock" && knockPlausible(m, fp)) ||
                            (m.type == "vc.knock2" && synchronized(lock) { joining?.invite?.host?.contentEquals(fp) == true })
                        if (!knock && certOf(fp) == null) {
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
        // Our addresses only to contacts, not to a guest or a host we are only in a call with.
        if (isContact(fp)) l.send(buildJsonObject { put("t", "peer.hello"); put("v", 1); put("addrs", addrsJson()) })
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
    private fun sendRaw(fp: ByteArray, v: JsonObject): Boolean {
        links[b64(fp)]?.let { return it.send(v) }
        // A member of our group call we have no connection to: the host passes it on, still
        // signed and encrypted between the two of us.
        val host = synchronized(lock) { conf?.takeIf { !it.isHost && it.has(fp) && v.type in setOf("vc.hello", "vc.hello2", "vc.env") }?.host } ?: return false
        val r = legWith(host) ?: return false
        return sendBody(r, buildJsonObject { put("t", "conf.fwd"); put("to", b64(fp)); put("m", v) })
    }
    /** The room of this device's leg with [fp] in the current group call. */
    private fun legWith(fp: ByteArray): String? = synchronized(lock) {
        val id = conf?.id ?: return null
        calls.entries.firstOrNull { (_, c) -> c.peer.contentEquals(fp) && c.conf?.contentEquals(id) == true && c.chan != null }?.key
    }
    /** Every leg of the current group call that is set up: room to fingerprint. */
    private fun legs(): List<Pair<String, ByteArray>> = synchronized(lock) {
        val id = conf?.id ?: return emptyList()
        calls.filter { (_, c) -> c.conf?.contentEquals(id) == true && c.chan != null }.map { it.key to it.value.peer }
    }
    private fun sendBody(room: String, body: JsonObject): Boolean {
        val (fp, env) = synchronized(lock) {
            val c = calls[room] ?: return false
            val ch = c.chan ?: return false
            c.peer to ch.seal(body)
        }
        return sendRaw(fp, env)
    }

    // ---- calls ----
    private fun busy() = busyElsewhere || synchronized(lock) { conf != null || calls.values.any { it.chan != null && it.phase != Phase.SETUP } }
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
            // An invite to a contact's group call: this device joins that room.
            val c = calls[room]
            if (c != null && !c.outgoing && c.phase == Phase.RINGING && c.conf != null) {
                if (conf != null) return false
                conf = Conf.joined(c.conf!!, c.peer, me, c.confMode)
            }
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
    /** Camera, microphone and sharing state ("video.state", "video.share"), "video.view" (pause or resume
     * sending me your camera) and trickled candidates ("video.ice"). */
    fun sendExtra(room: String, body: JsonObject): Boolean =
        body.type in setOf("video.ice", "video.state", "video.share", "video.view") && sendBody(room, body)
    fun mediaUp(room: String) = synchronized(lock) {
        calls[room]?.let { if (it.phase == Phase.CONNECTING) { it.phase = Phase.ACTIVE; if (it.answered == 0L) it.answered = System.currentTimeMillis() } }
    }
    fun activeRooms() = synchronized(lock) { calls.keys.toList() }
    private fun end(room: String, reason: String, tell: Boolean) {
        if (tell) sendBody(room, buildJsonObject { put("t", when (reason) { "declined" -> "video.decline"; "busy" -> "video.busy"; else -> "video.hangup" }); put("reason", reason) })
        val c = synchronized(lock) { calls.remove(room) } ?: return
        val now = System.currentTimeMillis()
        // A group call is one line in the history, from the leg with its host (for the host, none).
        val (inConf, log) = synchronized(lock) {
            val k = conf
            val inC = c.conf != null && k != null && k.id.contentEquals(c.conf)
            inC to (c.conf == null || !inC || (!k!!.isHost && k.host.contentEquals(c.peer)))
        }
        if (log) store.log(c.peer, c.since, now, if (c.outgoing) "out" else "in", if (c.conf != null) "group" else c.kind, if (c.answered > 0) "answered" else reason)
        ev("vcall.ended", "room" to room, "fp" to b64(c.peer), "reason" to reason, "words" to reasonWords(reason), "secs" to if (c.answered > 0) (now - c.answered) / 1000 else 0L,
            "conf" to c.conf?.let { b64(it) })
        if (inConf) legEnded(c.conf!!, c.peer)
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
                    val (kind, cid) = synchronized(lock) { val c = calls[room] ?: return; c.chan = ch; c.phase = Phase.RINGING; c.kind to c.conf }
                    val info = cid?.let { ringInfo(it) }
                    sendBody(room, buildJsonObject { put("t", "video.ring"); put("kind", kind); put("name", name()); info?.let { put("conf", it) } })
                    ev("vcall.progress", "room" to room, "fp" to b64(fp), "name" to nameOf(fp), "state" to "ringing", "outgoing" to true, "kind" to kind, "conf" to cid?.let { b64(it) })
                } catch (e: RefusedException) { refuse(room, e.why); end(room, "verify", false) }
            }
            "vc.knock" -> onKnock(fp, v)
            "vc.knock2" -> onKnockAnswer(fp, v)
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
            "video.ring" -> if (b["conf"] is JsonObject) { onConfRing(fp, room, b); return } else run {
                val kind = if (b.str("kind") == "audio") "audio" else "video"
                val busy = busyElsewhere || synchronized(lock) { calls.any { (k, c) -> k != room && c.chan != null && c.phase != Phase.SETUP } }
                if (busy) { end(room, "busy", true); return }
                synchronized(lock) { calls[room]?.let { it.phase = Phase.RINGING; it.kind = kind } }
                ev("vcall.incoming", "room" to room, "fp" to b64(fp), "name" to n, "kind" to kind)
            }
            "video.accept" -> {
                val ok = synchronized(lock) { calls[room]?.takeIf { it.outgoing && it.phase == Phase.RINGING }?.also { it.phase = Phase.CONNECTING; it.answered = System.currentTimeMillis() } != null }
                if (ok) {
                    val cid = synchronized(lock) { calls[room]?.conf }
                    ev("vcall.accepted", "room" to room, "fp" to b64(fp), "name" to n, "audioOnly" to ((b["audioOnly"] as? JsonPrimitive)?.booleanOrNull == true), "conf" to cid?.let { b64(it) })
                    if (cid != null) { confLegAccepted(cid, fp, room); emitConf() }
                }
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
            else -> if (b.type.startsWith("conf.")) onConfBody(fp, room, b) else if (b.type in setOf("video.ice", "video.state", "video.share", "video.view")) {
                // Through a group-call server the host's pictures come on its seat ("s:fp"), so
                // its camera and share states go there too.
                val viaServer = synchronized(lock) { conf?.let { c -> c.mode == ConfMode.SFU && calls[room]?.conf?.contentEquals(c.id) == true } == true }
                emit(JsonObject(b + ("t" to JsonPrimitive("vcall." + b.type.removePrefix("video."))) + ("room" to JsonPrimitive(if (viaServer) "s:${b64(fp)}" else room))))
            }
        }
    }


    // ---- group calls (core/src/vlink.rs, the same messages) ----
    private fun shortWords(v: JsonElement?) = ((v as? JsonPrimitive)?.contentOrNull ?: "").filter { !it.isISOControl() }.take(200)
    private fun meMember() = Member(me, key.cert.encoded, name(), false, addrs, 0)
    /** What the screen shows about the group call, with each person's leg (room). */
    fun confState(): JsonElement {
        val l = legs()
        return synchronized(lock) {
            val c = conf ?: return JsonNull
            val st = c.state(System.currentTimeMillis())
            if (c.mode != ConfMode.SFU) return JsonObject(st + ("legs" to buildJsonObject { l.forEach { (r, f) -> put(b64(f), r) } }))
            // Through a server: each other person is a seat of the one server connection ("s:fp").
            val seats = sfu?.seats.orEmpty().filter { (f, _) -> f != b64(me) && runCatching { c.has(Crypto.unb64x32(f)) }.getOrDefault(false) }
            JsonObject(st + mapOf(
                "legs" to buildJsonObject { seats.keys.forEach { put(it, "s:$it") } },
                "seats" to buildJsonObject { seats.forEach { (f, n) -> put(f, n) } },
                "sfuReady" to JsonPrimitive(sfuToken != null), "sfuUp" to JsonPrimitive(sfu != null), "sfuSet" to JsonPrimitive(false)))
        }
    }
    private fun emitConf() = ev("vconf", "state" to confState())
    /** The room's id, key number and media key (frame encryption with a group-call server). */
    fun confKey(): Triple<ByteArray, Int, ByteArray>? = synchronized(lock) { conf?.let { c -> c.key?.let { Triple(c.id, c.epoch, it) } } }
    fun inGroup() = synchronized(lock) { conf != null }
    /** Whether [room] is a leg of a group call (or rings for one). */
    fun isConfLeg(room: String) = synchronized(lock) { calls[room]?.conf != null }
    private fun ringInfo(id: ByteArray): JsonObject? = synchronized(lock) {
        val c = conf?.takeIf { it.id.contentEquals(id) } ?: return null
        buildJsonObject {
            put("id", b64(c.id)); put("host", b64(c.host)); put("mode", c.mode.s); put("count", c.members.size)
            put("names", JsonArray(c.members.take(6).map { JsonPrimitive(it.name) }))
        }
    }
    /** Starts a group call hosted here; with [from], the call in progress becomes its first leg. */
    fun confStart(from: String? = null): String {
        val id = synchronized(lock) {
            if (conf != null) throw ProtocolException("You are already in a group call.")
            val c = Conf.hostNew(meMember(), ConfMode.MESH)
            if (from != null) {
                val call = calls[from]?.takeIf { it.chan != null && it.conf == null } ?: throw ProtocolException("That call is over.")
                val k = store.contact(call.peer) ?: throw ProtocolException("not a contact")
                try { c.addContact(k.fp, k.cert, k.name, k.addrs) } catch (e: ConfRefused) { throw ProtocolException(e.message ?: "") }
                call.conf = c.id
            }
            conf = c
            c.id
        }
        if (from != null) broadcastRoom()
        emitConf()
        return b64(id)
    }
    /** The host invites a contact with one tap: it rings there like a call. Blocks while connecting. */
    fun confInvite(fp: ByteArray) {
        val id = synchronized(lock) {
            val c = conf ?: throw ProtocolException("No group call is in progress.")
            if (!c.isHost) throw ProtocolException("Only the host can add people.")
            if (c.has(fp)) throw ProtocolException("Already in the call.")
            c.cannotAdd()?.let { throw ProtocolException(it) }
            c.id
        }
        if (!isContact(fp)) throw ProtocolException("not a contact")
        callLeg(fp, id, true)
    }
    /** Sets up a leg of the group call to [fp]. Blocks while connecting. */
    private fun callLeg(fp: ByteArray, id: ByteArray, invite: Boolean): String {
        val roomB = VideoCrypto.random(16)
        val room = b64(roomB)
        val g = gen.incrementAndGet()
        val host = synchronized(lock) {
            calls[room] = Call(fp, true, "video", Phase.SETUP, null, null, System.currentTimeMillis(), 0, g, id, ConfMode.MESH)
            conf?.isHost == true
        }
        val linked = links.containsKey(b64(fp))
        if (!linked && (host || invite) && (!isContact(fp) || runCatching { connect(fp) }.isFailure)) { end(room, "offline", false); throw ProtocolException("not online") }
        val st = Started.start(key, fp, roomB)
        if (synchronized(lock) { calls[room]?.also { it.started = st } } == null) throw ProtocolException("cancelled")
        if (!sendRaw(fp, st.hello)) { end(room, "offline", false); throw ProtocolException("not online") }
        timers.schedule({
            val waiting = synchronized(lock) { calls[room]?.let { it.gen == g && (it.phase == Phase.SETUP || it.phase == Phase.RINGING) } == true }
            if (waiting) end(room, "no-answer", true)
        }, if (invite) ringForMs else LEG_SETUP_MS, TimeUnit.MILLISECONDS)
        return room
    }
    private fun onConfRing(fp: ByteArray, room: String, b: JsonObject) {
        val info = b["conf"] as JsonObject
        val id = try { VideoCrypto.unb64(info.str("id")).also { require(it.size == 16) } } catch (e: Exception) { return }
        val mode = ConfMode.parse(info.str("mode"))
        if (mode == ConfMode.SFU && !sfuCapable) {
            // This device cannot send its media encrypted frame by frame (docs/LIMITS.md).
            end(room, "busy", true)
            val wasJoining = synchronized(lock) { joining?.takeIf { it.invite.conf.contentEquals(id) }?.also { joining = null } != null }
            if (wasJoining) ev("vconf.join", "state" to "refused", "words" to SFU_WORDS)
            ev("vconf.note", "words" to "${nameOf(fp)} invited you to a group call through a group-call server. $SFU_WORDS")
            return
        }
        val leg: Boolean? = synchronized(lock) {
            val memberLeg = conf?.let { it.id.contentEquals(id) && it.has(fp) && !it.ended } == true
            val j = joining
            val hostLeg = !memberLeg && j != null && j.invite.conf.contentEquals(id) && j.invite.host.contentEquals(fp) && j.hostCert != null
            if (hostLeg && conf != null) return@synchronized null
            if (hostLeg) {
                conf = Conf.joined(id, fp, me, mode).also { it.hostCert = j!!.hostCert }
                joining = null
                if (j!!.restoreSignal !== NONE) signalRestore = j.restoreSignal
            }
            if (memberLeg || hostLeg) calls[room]?.let { it.conf = id; it.confMode = mode; it.phase = Phase.CONNECTING; it.answered = System.currentTimeMillis() }
            memberLeg || hostLeg
        }
        if (leg == null) { end(room, "busy", true); return }
        if (leg) {
            // Someone already in our call: no ringing, the leg just connects.
            sendBody(room, buildJsonObject { put("t", "video.accept"); put("audioOnly", false) })
            ev("vcall.leg", "room" to room, "fp" to b64(fp), "name" to nameOf(fp), "conf" to b64(id))
            emitConf()
            return
        }
        val busy = busyElsewhere || synchronized(lock) { conf != null || calls.any { (k, c) -> k != room && c.chan != null && c.phase != Phase.SETUP } }
        if (busy || !isContact(fp)) { end(room, "busy", true); return }
        synchronized(lock) { calls[room]?.let { it.phase = Phase.RINGING; it.conf = id; it.confMode = mode } }
        val names = (info["names"] as? JsonArray)?.take(6)?.map { JsonPrimitive(shortWords(it)) } ?: emptyList()
        ev("vcall.incoming", "room" to room, "fp" to b64(fp), "name" to nameOf(fp), "kind" to "video",
            "conf" to buildJsonObject { put("id", b64(id)); put("count", info.long("count")); put("names", JsonArray(names)); put("mode", mode.s) })
    }
    /** The host: an invited contact answered, or a guest's leg connected. */
    private fun confLegAccepted(id: ByteArray, fp: ByteArray, room: String) {
        val why: String? = synchronized(lock) {
            val c = conf?.takeIf { it.id.contentEquals(id) && it.isHost } ?: return
            if (c.has(fp)) null else {
                val k = store.contact(fp)
                if (k == null) "not a contact" else try { c.addContact(fp, k.cert, k.name, k.addrs); null } catch (e: ConfRefused) { e.message }
            }
        }
        if (why != null) { ev("vconf.note", "words" to why); end(room, "busy", true); return }
        broadcastRoom()
        emitConf()
    }
    /** The host tells every member who is in, and the current media key. */
    private fun broadcastRoom() {
        val (roster, keyMsg, members) = synchronized(lock) {
            val c = conf?.takeIf { it.isHost } ?: return
            Triple(c.roster(), c.keyMsg(), c.members.map { b64(it.fp) })
        }
        for ((r, f) in legs()) if (b64(f) in members) { sendBody(r, roster); keyMsg?.let { sendBody(r, it) } }
    }
    private fun toAllLegs(body: JsonObject) { for ((r, _) in legs()) sendBody(r, body) }
    /**
     * In a call through the server, the link to the host carries no media, so nothing else notices
     * a host that vanished (its app quit, its network went): when the host's seat on the server has
     * been empty for [HOST_GONE_MS], its link is taken as ended.
     */
    private fun watchHost(conn: SfuConn) {
        val host = synchronized(lock) { conf?.takeIf { !it.isHost }?.host } ?: return
        if (conn.seats.containsKey(b64(host))) { conn.hostSeen = true; conn.hostGoneAt = 0L; return }
        if (!conn.hostSeen || conn.hostGoneAt != 0L) return
        val at = System.currentTimeMillis()
        conn.hostGoneAt = at
        thread(isDaemon = true, name = "tl-sfu-host") {
            try { Thread.sleep(HOST_GONE_MS) } catch (_: InterruptedException) { return@thread }
            if (sfu !== conn || conn.hostGoneAt != at) return@thread
            log("video: the host left the group-call server and did not come back")
            val rooms = synchronized(lock) {
                val id = conf?.id ?: return@thread
                calls.filterValues { it.peer.contentEquals(host) && it.conf?.contentEquals(id) == true }.keys.toList()
            }
            rooms.forEach { end(it, "offline", false) }
        }
    }
    private fun legEnded(id: ByteArray, fp: ByteArray) {
        val host = synchronized(lock) {
            val c = conf?.takeIf { it.id.contentEquals(id) } ?: return
            if (c.isHost) c.left(fp) else { if (fp.contentEquals(c.host)) c.hostLeft = true; false }
        }
        if (host) broadcastRoom()
        val alone = synchronized(lock) { conf?.isHost == false && calls.values.none { it.conf?.contentEquals(id) == true } }
        if (alone) confOver("hangup") else emitConf()
    }
    private fun confOver(reason: String) {
        sfuClose()
        val (legs, was) = synchronized(lock) {
            val id = conf?.id
            val l = calls.filter { (_, c) -> id != null && c.conf?.contentEquals(id) == true }.keys.toList()
            val w = conf != null
            conf = null
            l to w
        }
        legs.forEach { end(it, "hangup", true) }
        restoreSignal()
        if (was) { ev("vconf.ended", "reason" to reason, "words" to reasonWords(reason)); emitConf() }
    }
    private fun restoreSignal() {
        val back = synchronized(lock) {
            val j = joining?.restoreSignal?.takeIf { it !== NONE }
            joining = null
            val r = j ?: signalRestore.takeIf { it !== NONE }
            signalRestore = NONE
            r
        } ?: return
        setSignal(back as? SignalUrl)
    }
    private fun onConfBody(fp: ByteArray, room: String, b: JsonObject) {
        var legConf = synchronized(lock) { calls[room]?.conf }
        when (b.type) {
            "conf.chat" -> {
                val text = b.str("text").filter { !it.isISOControl() || it == '\n' }.take(2000)
                if (text.isBlank()) return
                ev("vconf.chat", "room" to room, "from" to b64(fp), "name" to nameOf(fp), "text" to text, "ts" to System.currentTimeMillis(), "id" to shortWords(b["id"]))
            }
            "conf.hand" -> if (legConf != null) ev("vconf.hand", "from" to b64(fp), "up" to ((b["up"] as? JsonPrimitive)?.booleanOrNull == true))
            "conf.fwd" -> onForward(fp, b)
            "conf.leave" -> {}
            "conf.relay" -> onRelay(fp, b)
            "conf.token" -> {
                val ok = synchronized(lock) { conf?.let { c -> legConf?.contentEquals(c.id) == true && c.host.contentEquals(fp) && !c.isHost && b.str("conf") == b64(c.id) } == true }
                val t = b.str("token").take(2000)
                if (ok && t.isNotEmpty() && sfuCapable) { val first = sfuToken == null; sfuToken = t; if (first) emitConf() }
            }
            else -> {
                // The other side of a two-person call made it a group call: join that room.
                if (b.type == "conf.roster") synchronized(lock) {
                    if (legConf == null && conf == null && b.str("host") == b64(fp)) {
                        val id = try { VideoCrypto.unb64(b.str("conf")).also { require(it.size == 16) } } catch (e: Exception) { return }
                        conf = Conf.joined(id, fp, me, ConfMode.parse(b.str("mode")))
                        calls[room]?.conf = id
                        legConf = id
                    }
                }
                val r = try {
                    synchronized(lock) { val c = conf ?: return; if (legConf?.contentEquals(c.id) != true) return; c.apply(fp, b) }
                } catch (e: RefusedException) { log("video: refused a group call message that only the host may send: ${e.why.words}"); return }
                when (r) {
                    is Applied.Roster -> { r.left.forEach { f -> legWith(f)?.let { end(it, "hangup", false) } }; dialMembers(); emitConf() }
                    is Applied.Removed -> { legWith(r.fp)?.let { end(it, "hangup", true) }; emitConf() }
                    Applied.RemovedMe -> confOver("removed")
                    Applied.Ended -> confOver("ended")
                    Applied.MuteAll -> ev("vconf.muteall", "words" to "The host muted everyone. Unmute when you want to talk.")
                    is Applied.Mode -> when {
                        r.mode != ConfMode.SFU -> emitConf()
                        !sfuCapable -> confOver("sfu")
                        else -> {
                            // Through the server, only the leg to the host stays (for the room's messages).
                            val host = synchronized(lock) { conf?.host }
                            legs().filter { (_, f) -> host == null || !f.contentEquals(host) }.forEach { (rr, _) -> end(rr, "hangup", true) }
                            emitConf()
                        }
                    }
                    else -> emitConf()
                }
            }
        }
    }
    /** The host passes on chat, hands and camera or share states of the others (through a server). */
    private fun onRelay(fp: ByteArray, b: JsonObject) {
        val from = synchronized(lock) {
            val c = conf?.takeIf { it.host.contentEquals(fp) && !it.isHost } ?: return
            val f = try { Crypto.unb64x32(b.str("from")) } catch (e: Exception) { return }
            if (!c.has(f) || f.contentEquals(c.me)) return
            f
        }
        val m = b["m"] as? JsonObject ?: return
        when (m.type) {
            "conf.chat" -> {
                val text = m.str("text").filter { !it.isISOControl() || it == '\n' }.take(2000)
                if (text.isNotBlank()) ev("vconf.chat", "from" to b64(from), "name" to nameOf(from), "text" to text, "ts" to System.currentTimeMillis(), "id" to shortWords(m["id"]))
            }
            "conf.hand" -> ev("vconf.hand", "from" to b64(from), "up" to ((m["up"] as? JsonPrimitive)?.booleanOrNull == true))
            "video.share", "video.state" -> emit(JsonObject(m + ("t" to JsonPrimitive("vcall." + m.type.removePrefix("video."))) + ("room" to JsonPrimitive("s:${b64(from)}"))))
        }
    }

    // ---- the group-call server (core/src/vlink.rs sfu_join; docs/PROTOCOL.md) ----
    /** The current frame key: (key index, key material for libwebrtc's PBKDF2), or null. */
    fun sfuFrameKey(): Pair<Int, ByteArray>? = synchronized(lock) {
        val c = conf?.takeIf { it.mode == ConfMode.SFU } ?: return null
        val k = c.key ?: return null
        (c.epoch % ConfRules.KEY_RING) to ConfRules.mediaKey(k, c.id, c.epoch)
    }
    /** Joins the room's group-call server with our token and the media session's [offer]; returns
     *  the server's answer. Blocks up to 10 s. The connection stays open for the seating plan. */
    fun sfuJoin(offer: String): String {
        val (url, token) = synchronized(lock) {
            val c = conf?.takeIf { it.mode == ConfMode.SFU } ?: throw ProtocolException("The call does not use a group-call server.")
            c.sfu to (sfuToken ?: throw ProtocolException("No join token for the group-call server yet."))
        }
        val u = try { SignalUrl.parse(url) } catch (e: Exception) { throw ProtocolException("The group-call server's address is not valid.") }
        val (t, s) = try { signalDial(key, u) } catch (e: ProtocolException) { throw ProtocolException((e.message ?: "").replace("signaling server", "group-call server")) }
        val answer = try {
            s.soTimeout = 10_000
            Frame.write(t.output, buildJsonObject { put("t", "sfu.join"); put("token", token); put("sdp", offer) })
            var a: String? = null
            while (a == null) {
                val v = Frame.read(t.input, SIGNAL_MAX)
                when (v.type) {
                    "sfu.answer" -> a = v.str("sdp")
                    "sfu.error" -> throw ProtocolException("The group-call server refused: ${v.str("words").take(200)}")
                }
            }
            a
        } catch (e: SocketTimeoutException) { s.close(); throw ProtocolException("The group-call server did not answer.")
        } catch (e: Exception) { s.close(); throw e }
        val conn = SfuConn(gen.incrementAndGet(), s, t)
        sfu?.close()
        sfu = conn
        thread(isDaemon = true, name = "tl-sfu") {
            try {
                s.soTimeout = 20_000
                while (true) {
                    val v = try { Frame.read(t.input, SIGNAL_MAX) } catch (e: SocketTimeoutException) { if (!conn.send(buildJsonObject { put("t", "ping") })) break; continue }
                    when (v.type) {
                        "sfu.seats" -> {
                            conn.seats = (v["seats"] as? JsonObject)?.mapNotNull { (f, n) -> (n as? JsonPrimitive)?.intOrNull?.let { f to it } }?.toMap().orEmpty()
                            watchHost(conn)
                            emitConf()
                        }
                        "sfu.kicked" -> break
                    }
                }
            } catch (e: Exception) { /* closed */ }
            if (sfu === conn) {
                sfu = null
                runCatching { s.close() }
                ev("vconf.sfu", "state" to "closed", "words" to "The connection to the group-call server closed.")
                emitConf()
            }
        }
        return answer
    }
    /** Leaves the group-call server (the call is over for this device). */
    fun sfuClose() {
        sfuToken = null
        sfu?.also { sfu = null }?.close()
    }

    /** After a roster: set up legs to the members who joined before this device. */
    private fun dialMembers() {
        val (id, list) = synchronized(lock) {
            val c = conf?.takeIf { !it.ended } ?: return
            val have = calls.values.filter { it.conf?.contentEquals(c.id) == true }.map { b64(it.peer) }
            c.id to c.toDial().filter { b64(it.fp) !in have }
        }
        for (m in list) thread(isDaemon = true, name = "tl-conf-leg") {
            try { callLeg(m.fp, id, false) } catch (e: Exception) { log("video: a group call leg did not start: ${e.message}") }
        }
    }
    private fun onForward(fp: ByteArray, b: JsonObject) {
        val m = b["m"] as? JsonObject ?: return
        if (m.type !in setOf("vc.hello", "vc.hello2", "vc.env")) return
        val (host, to, from) = synchronized(lock) {
            val c = conf ?: return
            if (c.isHost) {
                val to = try { Crypto.unb64x32(b.str("to")) } catch (e: Exception) { return }
                // Only between two members, and only as the one it says it is from.
                val ok = c.has(fp) && c.has(to) && m.str("from") == b64(fp) && m.str("to") == b64(to)
                Triple(true, to.takeIf { ok }, fp)
            } else {
                val from = try { Crypto.unb64x32(b.str("from")) } catch (e: Exception) { return }
                val ok = fp.contentEquals(c.host) && c.has(from) && m.str("from") == b64(from) && m.str("to") == b64(c.me)
                Triple(false, c.me.takeIf { ok }, from)
            }
        }
        to ?: return
        if (host) legWith(to)?.let { sendBody(it, buildJsonObject { put("t", "conf.fwd"); put("from", b64(from)); put("m", m) }) }
        else handle(from, m)
    }

    // ---- what the host can do ----
    private fun <T> hostConf(f: (Conf) -> T): T = synchronized(lock) {
        val c = conf ?: throw ProtocolException("No group call is in progress.")
        if (!c.isHost) throw ProtocolException("Only the host can do that.")
        try { f(c) } catch (e: ConfRefused) { throw ProtocolException(e.message ?: "") }
    }
    /** A new invite link, valid for [minutes]. */
    fun confLink(minutes: Int): String {
        val sig = signalUrl?.toString() ?: ""
        val a = addrs
        val l = hostConf { it.makeInvite(System.currentTimeMillis(), minutes * 60_000L, sig, a).link() }
        emitConf()
        return l
    }
    fun confRevoke(inv: String?) {
        hostConf { c -> if (inv != null) { runCatching { c.revoke(VideoCrypto.unb64(inv)) }; Unit } else c.revokeAll() }
        emitConf()
    }
    private class Admitted(val m: Member, val w: Waiting, val k: ByteArray, val id: ByteArray)
    fun confAdmit(fp: ByteArray) {
        val a = hostConf { c ->
            val (m, w) = c.admit(fp)
            Admitted(m, w, c.anyInviteKey(w.inv) ?: throw ConfRefused("That invite is gone."), c.id)
        }
        sendRaw(fp, ConfRules.knockMsg("vc.knock2", a.k, a.w.room, a.id, a.w.inv, me, fp, System.currentTimeMillis(),
            buildJsonObject { put("state", "ok"); put("cert", b64(key.cert.encoded)) }))
        emitConf()
        thread(isDaemon = true, name = "tl-conf-leg") { try { callLeg(a.m.fp, a.id, false) } catch (e: Exception) { log("video: could not reach the guest: ${e.message}") } }
    }
    fun confRefuse(fp: ByteArray) {
        val (w, id, k) = hostConf { c ->
            val w = c.refuseWaiting(fp) ?: throw ConfRefused("That person is no longer waiting.")
            Triple(w, c.id, c.anyInviteKey(w.inv))
        }
        if (k != null) sendRaw(fp, ConfRules.knockMsg("vc.knock2", k, w.room, id, w.inv, me, fp, System.currentTimeMillis(),
            buildJsonObject { put("state", "no"); put("why", "The host did not let you in.") }))
        emitConf()
    }
    fun confRemove(fp: ByteArray) {
        val msg = hostConf { c -> c.remove(fp); c.control("conf.remove", buildJsonObject { put("fp", b64(fp)) }) }
        // Everyone hears it (the one removed too), then the others get the new key.
        toAllLegs(msg)
        legWith(fp)?.let { end(it, "hangup", false) }
        broadcastRoom()
        emitConf()
    }
    fun confLock(on: Boolean) { hostConf { it.locked = on }; broadcastRoom(); emitConf() }
    fun confWaitingRoom(on: Boolean) { hostConf { it.waitingRoom = on }; emitConf() }
    fun confMuteAll() = toAllLegs(hostConf { it.control("conf.muteall") })
    fun confEnd() {
        val msg = hostConf { c -> c.ended = true; c.revokeAll(); c.control("conf.end") }
        toAllLegs(msg)
        confOver("hangup")
    }
    /** Leave the group call; when the host leaves, the others stay together but nobody can join. */
    fun confLeave() {
        confOver("hangup")
        val j = synchronized(lock) { joining.also { joining = null } }
        if (j != null) {
            j.restoreSignal.takeIf { it !== NONE }?.let { setSignal(it as? SignalUrl) }
            ev("vconf.join", "state" to "cancelled", "words" to "Cancelled")
        }
    }
    /** A chat message to everyone in the call, encrypted on each leg. Not stored. */
    fun chat(text: String) {
        val t = text.take(2000)
        if (t.isBlank()) return
        val body = buildJsonObject { put("t", "conf.chat"); put("text", t); put("id", b64(VideoCrypto.random(8))) }
        var rooms = legs().map { it.first }
        if (rooms.isEmpty()) rooms = synchronized(lock) { calls.filter { (_, c) -> c.chan != null && (c.phase == Phase.CONNECTING || c.phase == Phase.ACTIVE) }.keys.toList() }
        if (rooms.isEmpty()) throw ProtocolException("The call is over.")
        rooms.forEach { sendBody(it, body) }
    }
    /** Camera, microphone and sharing state to everyone in the call. */
    fun sendExtraAll(body: JsonObject): Boolean {
        var rooms = legs().map { it.first }
        if (rooms.isEmpty()) rooms = synchronized(lock) { calls.filter { (_, c) -> c.chan != null && c.conf == null }.keys.toList() }
        var any = false
        rooms.forEach { any = sendExtra(it, body) || any }
        return any
    }
    fun confHand(up: Boolean) = toAllLegs(buildJsonObject { put("t", "conf.hand"); put("up", up) })

    // ---- knocks ----
    private fun knockPlausible(v: JsonObject, fp: ByteArray): Boolean {
        val k = try { Knock.parse(v) } catch (e: Exception) { return false }
        return synchronized(lock) {
            conf?.let { c -> c.isHost && k.t == "vc.knock" && k.conf.contentEquals(c.id) && k.to.contentEquals(c.me) && k.from.contentEquals(fp) && c.anyInviteKey(k.inv) != null } == true
        }
    }
    private fun onKnock(fp: ByteArray, v: JsonObject) {
        val now = System.currentTimeMillis()
        val (out, id) = synchronized(lock) { val c = conf ?: return; c.knock(v, fp, replay, now) to c.id }
        val k = try { Knock.parse(v) } catch (e: Exception) { return }
        fun answer(key: ByteArray, body: JsonObject) = ConfRules.knockMsg("vc.knock2", key, k.room, id, k.inv, me, fp, now, body)
        when (out) {
            is KnockOutcome.Refuse -> if (out.key == null) log("video: ignored a knock: ${out.why}")
                else sendRaw(fp, answer(out.key, buildJsonObject { put("state", "no"); put("why", out.why) }))
            is KnockOutcome.Wait -> {
                sendRaw(fp, answer(out.key, buildJsonObject { put("state", "wait") }))
                ev("vconf.knock", "fp" to b64(fp), "name" to nameOf(fp))
                emitConf()
            }
            is KnockOutcome.Admit -> {
                sendRaw(fp, answer(out.key, buildJsonObject { put("state", "ok"); put("cert", b64(key.cert.encoded)) }))
                emitConf()
                thread(isDaemon = true, name = "tl-conf-leg") { runCatching { callLeg(out.member.fp, id, false) } }
            }
        }
    }
    private fun onKnockAnswer(fp: ByteArray, v: JsonObject) {
        val k = try { Knock.parse(v) } catch (e: Exception) { return }
        val body = synchronized(lock) {
            val j = joining ?: return
            if (k.t != "vc.knock2" || !j.invite.host.contentEquals(fp) || !k.from.contentEquals(fp) || !k.to.contentEquals(me) || !k.room.contentEquals(j.room) || !k.conf.contentEquals(j.invite.conf)) return
            try { k.open(j.key) } catch (e: Exception) { return }
        }
        if (!replay.fresh(k.replayId(), k.ts, System.currentTimeMillis())) return
        when (body.str("state")) {
            "wait" -> ev("vconf.join", "state" to "waiting", "words" to "Waiting for the host to let you in…")
            "ok" -> {
                val cert = try { VideoCrypto.unb64(body.str("cert")).takeIf { Crypto.fingerprint(it).contentEquals(fp) } } catch (e: Exception) { null } ?: return
                synchronized(lock) { joining?.hostCert = cert }
                ev("vconf.join", "state" to "admitted", "words" to "Joining…")
            }
            else -> {
                val words = shortWords(body["why"])
                giveUpJoining()
                ev("vconf.join", "state" to "refused", "words" to words.ifEmpty { "The host did not let you in." })
            }
        }
    }
    private fun giveUpJoining() {
        val restore = synchronized(lock) { joining?.restoreSignal.also { joining = null } }
        if (restore != null && restore !== NONE) setSignal(restore as? SignalUrl)
    }
    /** Joins a group call with its invite link, as a guest: knocks, then waits. Blocks while reaching the host. */
    fun confJoin(link: String, guestName: String) {
        val inv = Invite.parse(link, System.currentTimeMillis())
        if (inv.host.contentEquals(me)) throw ProtocolException("This is the link to your own call.")
        if (busy() || synchronized(lock) { joining != null }) throw ProtocolException("You are already in a call.")
        val kk = ConfRules.knockKey(inv.key, inv.conf, inv.inv)
        val room = VideoCrypto.random(16)
        synchronized(lock) { joining = Joining(inv, room, kk) }
        ev("vconf.join", "state" to "knocking", "words" to "Reaching the host…")
        val n = ConfRules.cleanName(guestName, name())
        val knock = ConfRules.knockMsg("vc.knock", kk, room, inv.conf, inv.inv, me, inv.host, System.currentTimeMillis(),
            buildJsonObject { put("name", n); put("cert", b64(key.cert.encoded)) })
        val reached = reachHost(inv, knock)
        if (reached == false && !sendRaw(inv.host, knock)) { giveUpJoining(); throw ProtocolException("The host could not be reached.") }
        if (reached == null) {
            giveUpJoining()
            ev("vconf.join", "state" to "refused", "words" to "The host could not be reached.")
            throw ProtocolException("The host could not be reached. Check that the host is still in the call and that the link is complete.")
        }
    }
    /** true: reached directly, the knock already sent first; false: reached, send it; null: not reached. */
    private fun reachHost(inv: Invite, knock: JsonObject): Boolean? {
        if (links.containsKey(b64(inv.host))) return false
        val at = inv.addrs.filter { !lanOnly || isLocalAddr(it) }
        if (at.isNotEmpty() && !signalOnly) {
            val got = LinkedBlockingQueue<Any>()
            val left = AtomicInteger(at.size)
            val taken = AtomicBoolean(false)
            for (a in at) thread(isDaemon = true, name = "tl-conf-dial") {
                try {
                    val (t, s, cert) = dial(a, inv.host)
                    if (Crypto.fingerprint(cert).contentEquals(inv.host) && taken.compareAndSet(false, true)) got.add(t to s) else s.close()
                } catch (_: Exception) {}
                if (left.decrementAndGet() == 0) got.add(Unit)
            }
            val r = got.poll(if (inv.signal.isEmpty()) 6000 else 3000, TimeUnit.MILLISECONDS)
            taken.set(true)
            @Suppress("UNCHECKED_CAST")
            val ts = r as? Pair<TlsStream, Socket>
            if (ts != null) {
                val (t, s) = ts
                // The host only keeps a stranger's connection whose first message is a knock.
                val sent = try { Frame.write(t.output, knock); true } catch (e: Exception) { s.close(); false }
                if (sent) {
                    val ready = SynchronousQueue<Unit>()
                    thread(isDaemon = true, name = "tl-peer-link") { try { link(inv.host, t, s, null, ready) } catch (_: Exception) {} }
                    ready.poll(5, TimeUnit.SECONDS)
                    return true
                }
            }
        }
        if (inv.signal.isEmpty() || lanOnly) return null
        val url = try { SignalUrl.parse(inv.signal) } catch (e: Exception) { return null }
        val cur = signalUrl
        if (cur != url) { synchronized(lock) { joining?.restoreSignal = cur }; setSignal(url) }
        val end = System.currentTimeMillis() + 8000
        var conn = signal
        while (conn == null && System.currentTimeMillis() < end) { Thread.sleep(50); conn = signal }
        conn ?: return null
        val q = LinkedBlockingQueue<Boolean>()
        asks[b64(inv.host)] = q
        if (conn.send(buildJsonObject { put("t", "sig.ask"); put("fp", b64(inv.host)) }) && q.poll(5, TimeUnit.SECONDS) == true) { viaServer(inv.host, conn); return false }
        return null
    }

    companion object {
        /** Only call setup goes through a signaling server. */
        val RELAYED = setOf("vc.hello", "vc.hello2", "vc.env", "vc.knock", "vc.knock2")
        private val NONE = Any()
        /** How long a group call's leg between two members may take to answer. */
        const val LEG_SETUP_MS = 20_000L
        const val SIGNAL_MAX = 64 * 1024
        /** How long the host's seat on a group-call server may stay empty before the host counts as gone. */
        const val HOST_GONE_MS = 20_000L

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
