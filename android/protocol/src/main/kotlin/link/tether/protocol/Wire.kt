package link.tether.protocol

import kotlinx.serialization.json.*
import java.io.*
import java.nio.ByteBuffer
import javax.net.ssl.*
import kotlin.concurrent.withLock
import java.net.Socket
import java.security.Principal
import java.security.PrivateKey
import java.security.cert.CertificateException
import java.security.cert.X509Certificate

open class ProtocolException(m: String) : IOException(m)

fun JsonObject.str(k: String) = (this[k] as? JsonPrimitive)?.contentOrNull ?: ""
fun JsonObject.long(k: String) = (this[k] as? JsonPrimitive)?.longOrNull ?: 0L
fun JsonObject.strings(k: String) = (this[k] as? JsonArray)?.mapNotNull { (it as? JsonPrimitive)?.contentOrNull } ?: emptyList()
val JsonObject.type get() = str("t")

object Frame {
    const val MAX = 4 * 1024 * 1024

    /** [max] is smaller for peers that are not authenticated yet. */
    fun read(i: InputStream, max: Int = MAX): JsonObject {
        val d = DataInputStream(i)
        val n = d.readInt()
        if (n < 0 || n > max) throw ProtocolException("frame too large")
        // Grows as bytes arrive, so a bogus length alone cannot exhaust memory.
        val out = ByteArrayOutputStream(minOf(n, 65536))
        val buf = ByteArray(16384)
        var left = n
        while (left > 0) {
            val k = d.read(buf, 0, minOf(left, buf.size))
            if (k < 0) throw EOFException()
            out.write(buf, 0, k); left -= k
        }
        val v = try { Json.parseToJsonElement(out.toString("UTF-8")) as? JsonObject } catch (e: IllegalArgumentException) { null }
        if (v == null || v.type.isEmpty()) throw ProtocolException("bad message")
        return v
    }

    fun write(o: OutputStream, v: JsonObject) {
        val b = v.toString().toByteArray()
        if (b.size > MAX) throw ProtocolException("message too large")
        o.write(ByteBuffer.allocate(4 + b.size).putInt(b.size).put(b).array())
        o.flush()
    }
}

class DeviceKey(val key: PrivateKey, val cert: X509Certificate) {
    val fingerprint: ByteArray get() = Crypto.fingerprint(cert.encoded)
}

/**
 * TLS 1.3 client over any pair of streams (TCP or Bluetooth).
 * [pin] is the only accepted server certificate; null accepts any and is for code pairing only.
 */
class TlsStream(private val rawIn: InputStream, private val rawOut: OutputStream, key: DeviceKey, pin: ByteArray?, server: Boolean = false) : Closeable {
    private val engine: SSLEngine = context(key, pin, server).createSSLEngine().apply {
        useClientMode = !server
        // As a server (video-call contacts only), any client certificate is let in here; the
        // caller then checks it against the contact list before anything else is said.
        if (server) needClientAuth = true
        enabledProtocols = arrayOf("TLSv1.3")
    }
    private val writeLock = java.util.concurrent.locks.ReentrantLock()
    private var net = ByteBuffer.allocate(engine.session.packetBufferSize * 2)
    private var app = ByteBuffer.allocate(engine.session.applicationBufferSize * 2).apply { flip() }
    private val wrapOut = ByteBuffer.allocate(engine.session.packetBufferSize * 2)
    @Volatile private var eof = false
    lateinit var peer: ByteArray private set
    /** The other side's certificate (DER). */
    lateinit var peerCert: ByteArray private set

    fun handshake() {
        engine.beginHandshake()
        while (true) {
            when (engine.handshakeStatus) {
                SSLEngineResult.HandshakeStatus.NEED_WRAP -> wrap(EMPTY)
                SSLEngineResult.HandshakeStatus.NEED_TASK -> tasks()
                SSLEngineResult.HandshakeStatus.FINISHED, SSLEngineResult.HandshakeStatus.NOT_HANDSHAKING -> break
                else -> if (!unwrap()) throw EOFException("closed during TLS handshake")
            }
        }
        if (engine.session.protocol != "TLSv1.3") throw ProtocolException("TLS 1.3 required")
        peerCert = engine.session.peerCertificates[0].encoded
        peer = Crypto.fingerprint(peerCert)
    }

    val input: InputStream = object : InputStream() {
        private val one = ByteArray(1)
        override fun read() = if (read(one, 0, 1) < 0) -1 else one[0].toInt() and 0xff
        override fun read(b: ByteArray, off: Int, len: Int): Int {
            if (len == 0) return 0
            while (!app.hasRemaining()) {
                if (eof || !unwrap()) return -1
                afterUnwrap()
            }
            return minOf(len, app.remaining()).also { app.get(b, off, it) }
        }
    }
    val output: OutputStream = object : OutputStream() {
        override fun write(b: Int) = write(byteArrayOf(b.toByte()))
        override fun write(b: ByteArray, off: Int, len: Int) {
            val src = ByteBuffer.wrap(b, off, len)
            writeLock.withLock { while (src.hasRemaining()) wrap(src) }
        }
        override fun flush() = rawOut.flush()
    }

    private fun afterUnwrap() {
        while (true) when (engine.handshakeStatus) {
            SSLEngineResult.HandshakeStatus.NEED_TASK -> tasks()
            SSLEngineResult.HandshakeStatus.NEED_WRAP -> { if (engine.isOutboundDone) return; wrap(EMPTY) }
            else -> return
        }
    }

    private fun tasks() { while (true) (engine.delegatedTask ?: return).run() }

    private fun wrap(src: ByteBuffer) = writeLock.withLock {
        wrapOut.clear()
        val r = engine.wrap(src, wrapOut)
        wrapOut.flip()
        if (wrapOut.hasRemaining()) {
            rawOut.write(wrapOut.array(), 0, wrapOut.limit())
            rawOut.flush()
        }
        if (r.status == SSLEngineResult.Status.CLOSED && src.hasRemaining()) throw IOException("connection closed")
    }

    /** Processes at least one record or reads more bytes; false at end of stream. */
    private fun unwrap(): Boolean {
        app.compact()
        try {
            while (true) {
                net.flip()
                val r = if (net.hasRemaining()) engine.unwrap(net, app) else null
                net.compact()
                when (r?.status) {
                    SSLEngineResult.Status.OK -> return true
                    SSLEngineResult.Status.CLOSED -> { eof = true; return false }
                    SSLEngineResult.Status.BUFFER_OVERFLOW ->
                        app = ByteBuffer.allocate(app.capacity() * 2).also { app.flip(); it.put(app) }
                    else -> {
                        if (!net.hasRemaining()) net = ByteBuffer.allocate(net.capacity() * 2).also { net.flip(); it.put(net) }
                        val n = rawIn.read(net.array(), net.position(), net.remaining())
                        // Without a TLS close_notify this is truncation, but every message is
                        // length-prefixed so a cut message is still detected.
                        if (n < 0) { eof = true; return false }
                        net.position(net.position() + n)
                    }
                }
            }
        } finally {
            app.flip()
        }
    }

    override fun close() {
        // Say goodbye only if no writer is stuck; closing the streams below frees a stuck one.
        if (writeLock.tryLock()) try { engine.closeOutbound(); wrap(EMPTY) } catch (_: Exception) {} finally { writeLock.unlock() }
        try { rawOut.close() } catch (_: Exception) {}
        try { rawIn.close() } catch (_: Exception) {}
    }

    companion object {
        private val EMPTY: ByteBuffer get() = ByteBuffer.allocate(0)

        private fun context(k: DeviceKey, pin: ByteArray?, server: Boolean): SSLContext {
            val km = object : X509ExtendedKeyManager() {
                override fun getClientAliases(t: String?, i: Array<Principal>?) = arrayOf("device")
                override fun chooseClientAlias(t: Array<String>?, i: Array<Principal>?, s: Socket?) = "device"
                override fun chooseEngineClientAlias(t: Array<String>?, i: Array<Principal>?, e: SSLEngine?) = "device"
                override fun getServerAliases(t: String?, i: Array<Principal>?): Array<String>? = if (server) arrayOf("device") else null
                override fun chooseServerAlias(t: String?, i: Array<Principal>?, s: Socket?): String? = if (server) "device" else null
                override fun chooseEngineServerAlias(t: String?, i: Array<Principal>?, e: SSLEngine?): String? = if (server) "device" else null
                override fun getCertificateChain(a: String?) = arrayOf(k.cert)
                override fun getPrivateKey(a: String?) = k.key
            }
            // The server's identity is its exact certificate, not a CA or host name.
            val tm = object : X509ExtendedTrustManager() {
                private fun check(c: Array<X509Certificate>) {
                    if (c.isEmpty()) throw CertificateException("no certificate")
                    if (pin != null && !Crypto.same(Crypto.fingerprint(c[0].encoded), pin))
                        throw CertificateException("not the paired computer")
                }
                override fun checkServerTrusted(c: Array<X509Certificate>, a: String) = check(c)
                override fun checkServerTrusted(c: Array<X509Certificate>, a: String, s: Socket?) = check(c)
                override fun checkServerTrusted(c: Array<X509Certificate>, a: String, e: SSLEngine?) = check(c)
                private fun client(c: Array<X509Certificate>) { if (!server || c.isEmpty()) throw CertificateException() }
                override fun checkClientTrusted(c: Array<X509Certificate>, a: String) = client(c)
                override fun checkClientTrusted(c: Array<X509Certificate>, a: String, s: Socket?) = client(c)
                override fun checkClientTrusted(c: Array<X509Certificate>, a: String, e: SSLEngine?) = client(c)
                override fun getAcceptedIssuers() = arrayOf<X509Certificate>()
            }
            return SSLContext.getInstance("TLSv1.3").apply { init(arrayOf(km), arrayOf(tm), null) }
        }
    }
}
