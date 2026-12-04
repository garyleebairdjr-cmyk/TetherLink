package link.tether.protocol

import kotlinx.serialization.json.*
import java.math.BigInteger
import java.nio.ByteBuffer
import java.security.*
import java.security.cert.CertificateFactory
import java.security.cert.X509Certificate
import java.security.interfaces.ECPublicKey
import java.security.spec.ECGenParameterSpec
import java.security.spec.ECPoint
import java.security.spec.ECPublicKeySpec
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyAgreement
import javax.crypto.Mac
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * Video calls between Tether Link installs: the call handshake, encrypted envelopes, the binding of
 * the WebRTC DTLS fingerprint, safety numbers. The same scheme as core/src/peer.rs; both are checked
 * against testvectors/video-v1.json. The identity key only signs (it stays in Android's Keystore);
 * each call agrees fresh ephemeral keys.
 */
object VideoCrypto {
    const val SKEW_MS = 120_000L
    const val MAX_BODY = 64 * 1024
    private val HS = "tl-video-hs-v1\u0000".toByteArray()
    private val ENV = "tl-video-env-v1\u0000".toByteArray()
    private val BIND = "tl-video-bind-v1\u0000".toByteArray()

    fun unb64(s: String): ByteArray = try { Base64.getUrlDecoder().decode(s) } catch (e: IllegalArgumentException) { throw ProtocolException("bad base64") }
    private fun cat(vararg p: ByteArray): ByteArray = p.fold(ByteArray(0)) { a, b -> a + b }
    private fun be8(n: Long) = ByteBuffer.allocate(8).putLong(n).array()
    private fun be2(n: Int) = byteArrayOf((n shr 8).toByte(), n.toByte())
    fun random(n: Int) = ByteArray(n).also { SecureRandom().nextBytes(it) }

    fun cert(der: ByteArray): X509Certificate =
        CertificateFactory.getInstance("X.509").generateCertificate(der.inputStream()) as X509Certificate

    fun sign(key: PrivateKey, msg: ByteArray): ByteArray =
        Signature.getInstance("SHA256withECDSA").run { initSign(key); update(msg); sign() }

    fun verify(certDer: ByteArray, msg: ByteArray, sig: ByteArray): Boolean = try {
        Signature.getInstance("SHA256withECDSA").run { initVerify(cert(certDer).publicKey); update(msg); verify(sig) }
    } catch (e: Exception) { false }

    // ---- uncompressed P-256 points ----
    private val P256 by lazy { (KeyPairGenerator.getInstance("EC").apply { initialize(ECGenParameterSpec("secp256r1")) }.generateKeyPair().public as ECPublicKey).params }
    private fun fixed32(n: BigInteger): ByteArray { val b = n.toByteArray(); return if (b.size >= 32) b.copyOfRange(b.size - 32, b.size) else ByteArray(32 - b.size) + b }
    fun point(k: ECPublicKey): ByteArray = byteArrayOf(4) + fixed32(k.w.affineX) + fixed32(k.w.affineY)
    fun publicKey(p: ByteArray): PublicKey {
        if (p.size != 65 || p[0] != 4.toByte()) throw ProtocolException("bad key")
        val spec = ECPublicKeySpec(ECPoint(BigInteger(1, p.copyOfRange(1, 33)), BigInteger(1, p.copyOfRange(33, 65))), P256)
        return KeyFactory.getInstance("EC").generatePublic(spec)
    }
    fun ephemeral(): KeyPair = KeyPairGenerator.getInstance("EC").apply { initialize(ECGenParameterSpec("secp256r1")) }.generateKeyPair()
    fun ecdh(mine: PrivateKey, theirs: ByteArray): ByteArray =
        KeyAgreement.getInstance("ECDH").run { init(mine); doPhase(publicKey(theirs), true); generateSecret() }

    fun hsBlob(room: ByteArray, from: ByteArray, to: ByteArray, role: Int, ts: Long, eph: ByteArray, peerEph: ByteArray) =
        cat(HS, room, from, to, byteArrayOf(role.toByte()), be8(ts), eph, peerEph)

    private fun hmac(key: ByteArray, vararg parts: ByteArray) =
        Mac.getInstance("HmacSHA256").run { init(SecretKeySpec(key, "HmacSHA256")); parts.forEach(::update); doFinal() }

    /** (key A→B, key B→A), where A started the call. HKDF-SHA256, 64 bytes. */
    fun derive(z: ByteArray, room: ByteArray, a: ByteArray, b: ByteArray, ephA: ByteArray, ephB: ByteArray): Pair<ByteArray, ByteArray> {
        val prk = hmac(room, z)
        val info = cat(ENV, a, b, ephA, ephB)
        val t1 = hmac(prk, info, byteArrayOf(1))
        val t2 = hmac(prk, t1, info, byteArrayOf(2))
        return t1 to t2
    }

    fun envHeader(from: ByteArray, to: ByteArray, room: ByteArray, seq: Long) = cat(ENV, from, to, room, be8(seq))
    private fun gcm(mode: Int, key: ByteArray, from: ByteArray, to: ByteArray, room: ByteArray, seq: Long, data: ByteArray): ByteArray =
        Cipher.getInstance("AES/GCM/NoPadding").run {
            init(mode, SecretKeySpec(key, "AES"), GCMParameterSpec(128, ByteArray(4) + be8(seq)))
            updateAAD(envHeader(from, to, room, seq))
            doFinal(data)
        }
    fun seal(key: ByteArray, from: ByteArray, to: ByteArray, room: ByteArray, seq: Long, plain: ByteArray) = gcm(Cipher.ENCRYPT_MODE, key, from, to, room, seq, plain)
    fun open(key: ByteArray, from: ByteArray, to: ByteArray, room: ByteArray, seq: Long, ct: ByteArray): ByteArray? =
        try { gcm(Cipher.DECRYPT_MODE, key, from, to, room, seq, ct) } catch (e: GeneralSecurityException) { null }

    fun bindBlob(room: ByteArray, from: ByteArray, to: ByteArray, role: Int, ts: Long, nonce: ByteArray, dtls: String) =
        dtls.toByteArray().let { cat(BIND, room, from, to, byteArrayOf(role.toByte()), be8(ts), nonce, be2(it.size), it) }

    /** The value of the SDP's `a=fingerprint:` lines ("sha-256 AB:CD:…"); null unless all agree. */
    fun sdpFingerprint(sdp: String): String? {
        var found: String? = null
        for (l in sdp.lines()) {
            val v = l.trim().removePrefix("a=fingerprint:").takeIf { it != l.trim() }?.trim() ?: continue
            val sp = v.indexOf(' ').takeIf { it > 0 } ?: return null
            val f = v.substring(0, sp).lowercase() + " " + v.substring(sp + 1).trim().uppercase()
            if (found != null && found != f) return null
            found = f
        }
        return found?.takeIf { it.startsWith("sha-256 ") }
    }

    fun safetyNumber(a: ByteArray, b: ByteArray): String {
        val (lo, hi) = if (compare(a, b) <= 0) a to b else b to a
        val h = MessageDigest.getInstance("SHA-512").run { update("tl-safety-v1\u0000".toByteArray()); update(lo); update(hi); digest() }
        return (0 until 12).joinToString(" ") { i ->
            val n = (0 until 5).fold(0L) { acc, j -> (acc shl 8) or (h[i * 5 + j].toLong() and 0xff) }
            (n % 100000).toString().padStart(5, '0')
        }
    }
    private fun compare(a: ByteArray, b: ByteArray): Int {
        for (i in a.indices) { val d = (a[i].toInt() and 0xff) - (b[i].toInt() and 0xff); if (d != 0) return d }
        return 0
    }
    fun shortFp(fp: ByteArray) = fp.take(8).chunked(2).joinToString(" ") { "%02X%02X".format(it[0], it[1]) }
}

enum class Refused(val words: String) {
    MALFORMED("malformed message"), NOT_FOR_ME("not addressed to this device"), BAD_SIGNATURE("signature does not match the contact"),
    STALE("too old or from the future"), REPLAYED("replayed"), FINGERPRINT_MISMATCH("encryption key does not match the signed one"),
}
class RefusedException(val why: Refused) : java.io.IOException("refused: ${why.words}")

/** Signed messages seen recently, so a replayed one is refused. */
class Replay {
    private val seen = HashMap<String, Long>()
    @Synchronized fun fresh(id: ByteArray, ts: Long, now: Long): Boolean {
        seen.values.removeAll { now - it > 2 * VideoCrypto.SKEW_MS }
        val k = Crypto.b64(id)
        if (Math.abs(now - ts) > VideoCrypto.SKEW_MS || k in seen) return false
        seen[k] = now
        return true
    }
    fun refuse(ts: Long, now: Long): Nothing = throw RefusedException(if (Math.abs(now - ts) > VideoCrypto.SKEW_MS) Refused.STALE else Refused.REPLAYED)
}

class Hello(val room: ByteArray, val from: ByteArray, val to: ByteArray, val ts: Long, val eph: ByteArray, val sig: ByteArray) {
    companion object {
        fun parse(v: JsonObject): Hello = try {
            if (v.long("v") != 1L) throw ProtocolException("version")
            Hello(VideoCrypto.unb64(v.str("room")).also { require(it.size == 16) }, Crypto.unb64x32(v.str("from")), Crypto.unb64x32(v.str("to")),
                (v["ts"] as JsonPrimitive).long, VideoCrypto.unb64(v.str("eph")).also { require(it.size == 65) }, VideoCrypto.unb64(v.str("sig")))
        } catch (e: Exception) { throw RefusedException(Refused.MALFORMED) }
    }
}

private fun helloMsg(t: String, room: ByteArray, me: ByteArray, peer: ByteArray, ts: Long, eph: ByteArray, sig: ByteArray) = buildJsonObject {
    put("t", t); put("v", 1); put("room", Crypto.b64(room)); put("from", Crypto.b64(me)); put("to", Crypto.b64(peer))
    put("ts", ts); put("eph", Crypto.b64(eph)); put("sig", Crypto.b64(sig))
}

/** The caller's side of the handshake, until the callee's `vc.hello2` arrives. */
class Started private constructor(val room: ByteArray, private val me: ByteArray, private val peer: ByteArray, private val eph: KeyPair, val hello: JsonObject) {
    private val ephPub = VideoCrypto.point(eph.public as ECPublicKey)
    companion object {
        fun start(key: DeviceKey, peer: ByteArray, room: ByteArray = VideoCrypto.random(16), now: Long = System.currentTimeMillis()): Started {
            val eph = VideoCrypto.ephemeral()
            val pub = VideoCrypto.point(eph.public as ECPublicKey)
            val sig = VideoCrypto.sign(key.key, VideoCrypto.hsBlob(room, key.fingerprint, peer, 0, now, pub, ByteArray(65)))
            return Started(room, key.fingerprint, peer, eph, helloMsg("vc.hello", room, key.fingerprint, peer, now, pub, sig))
        }
    }
    fun finish(reply: JsonObject, peerCert: ByteArray, replay: Replay, now: Long = System.currentTimeMillis()): Channel {
        val h = Hello.parse(reply)
        if (reply.type != "vc.hello2" || !h.room.contentEquals(room) || !h.to.contentEquals(me) || !h.from.contentEquals(peer) ||
            !Crypto.fingerprint(peerCert).contentEquals(peer)) throw RefusedException(Refused.NOT_FOR_ME)
        if (!VideoCrypto.verify(peerCert, VideoCrypto.hsBlob(h.room, h.from, h.to, 1, h.ts, h.eph, ephPub), h.sig)) throw RefusedException(Refused.BAD_SIGNATURE)
        if (!replay.fresh(h.from + h.eph, h.ts, now)) replay.refuse(h.ts, now)
        val (ab, ba) = VideoCrypto.derive(VideoCrypto.ecdh(eph.private, h.eph), room, me, peer, ephPub, h.eph)
        return Channel(room, me, peer, ab, ba)
    }
}

object VideoHandshake {
    /** The callee's side: checks a `vc.hello` from a pinned contact; returns the channel and the `vc.hello2` to send. */
    fun accept(key: DeviceKey, hello: JsonObject, peerCert: ByteArray, replay: Replay, now: Long = System.currentTimeMillis()): Pair<Channel, JsonObject> {
        val me = key.fingerprint
        val h = Hello.parse(hello)
        if (hello.type != "vc.hello" || !h.to.contentEquals(me) || !Crypto.fingerprint(peerCert).contentEquals(h.from)) throw RefusedException(Refused.NOT_FOR_ME)
        if (!VideoCrypto.verify(peerCert, VideoCrypto.hsBlob(h.room, h.from, h.to, 0, h.ts, h.eph, ByteArray(65)), h.sig)) throw RefusedException(Refused.BAD_SIGNATURE)
        if (!replay.fresh(h.from + h.eph, h.ts, now)) replay.refuse(h.ts, now)
        val eph = VideoCrypto.ephemeral()
        val pub = VideoCrypto.point(eph.public as ECPublicKey)
        val sig = VideoCrypto.sign(key.key, VideoCrypto.hsBlob(h.room, me, h.from, 1, now, pub, h.eph))
        val (ab, ba) = VideoCrypto.derive(VideoCrypto.ecdh(eph.private, h.eph), h.room, h.from, me, h.eph, pub)
        return Channel(h.room, me, h.from, ba, ab) to helloMsg("vc.hello2", h.room, me, h.from, now, pub, sig)
    }
}

/** An open, encrypted, two-way signaling channel for one call. */
class Channel(val room: ByteArray, val me: ByteArray, val peer: ByteArray, private val tx: ByteArray, private val rx: ByteArray) {
    companion object {
        /** How far back an envelope may arrive late: a group call's host forwards on another path. As core/src/peer.rs. */
        const val WINDOW = 64L
    }
    private var txSeq = 0L
    /** The highest number received, and which of the [WINDOW] before it were received too. */
    private var rxSeq = -1L
    private var rxSeen = 0L

    @Synchronized fun seal(body: JsonObject): JsonObject {
        val seq = txSeq++
        val ct = VideoCrypto.seal(tx, me, peer, room, seq, body.toString().toByteArray())
        return buildJsonObject {
            put("t", "vc.env"); put("room", Crypto.b64(room)); put("from", Crypto.b64(me)); put("to", Crypto.b64(peer)); put("seq", seq); put("ct", Crypto.b64(ct))
        }
    }
    @Synchronized fun open(env: JsonObject): JsonObject {
        val (r, f, t) = try { Triple(VideoCrypto.unb64(env.str("room")), Crypto.unb64x32(env.str("from")), Crypto.unb64x32(env.str("to"))) }
            catch (e: Exception) { throw RefusedException(Refused.MALFORMED) }
        if (!r.contentEquals(room) || !f.contentEquals(peer) || !t.contentEquals(me)) throw RefusedException(Refused.NOT_FOR_ME)
        val seq = (env["seq"] as? JsonPrimitive)?.longOrNull?.takeIf { it >= 0 } ?: throw RefusedException(Refused.MALFORMED)
        // One that arrives a little late, after a newer one, is still opened; each number only once.
        if (rxSeq >= 0 && (seq == rxSeq || (seq < rxSeq && (rxSeq - seq > WINDOW || (rxSeen ushr (rxSeq - seq - 1).toInt()) and 1L == 1L))))
            throw RefusedException(Refused.REPLAYED)
        val ct = VideoCrypto.unb64(env.str("ct"))
        if (ct.size > VideoCrypto.MAX_BODY) throw RefusedException(Refused.MALFORMED)
        val plain = VideoCrypto.open(rx, f, t, r, seq, ct) ?: throw RefusedException(Refused.BAD_SIGNATURE)
        // Only now, once it opened: a forged envelope must not mark a number as seen.
        when {
            rxSeq < 0 -> rxSeq = seq
            seq < rxSeq -> rxSeen = rxSeen or (1L shl (rxSeq - seq - 1).toInt())
            else -> {
                val up = seq - rxSeq
                rxSeen = if (up > WINDOW) 0L else ((rxSeen shl (up - 1).toInt()) shl 1) or (1L shl (up - 1).toInt())
                rxSeq = seq
            }
        }
        return try { Json.parseToJsonElement(plain.decodeToString()).jsonObject } catch (e: Exception) { throw RefusedException(Refused.MALFORMED) }
    }

    /** Signs our SDP's DTLS fingerprint. [role] 0 = offer, 1 = answer. */
    fun bind(key: DeviceKey, role: Int, sdp: String, now: Long = System.currentTimeMillis()): JsonObject {
        val dtls = VideoCrypto.sdpFingerprint(sdp) ?: throw ProtocolException("the SDP has no single sha-256 fingerprint")
        val n = VideoCrypto.random(16)
        val sig = VideoCrypto.sign(key.key, VideoCrypto.bindBlob(room, me, peer, role, now, n, dtls))
        return buildJsonObject { put("ts", now); put("nonce", Crypto.b64(n)); put("sig", Crypto.b64(sig)) }
    }
    /** Checks the peer's binding of the DTLS fingerprint in [sdp]. Media must not start without it. */
    fun checkBind(peerCert: ByteArray, role: Int, sdp: String, bind: JsonObject, replay: Replay, now: Long = System.currentTimeMillis()) {
        val dtls = VideoCrypto.sdpFingerprint(sdp) ?: throw RefusedException(Refused.FINGERPRINT_MISMATCH)
        val ts = (bind["ts"] as? JsonPrimitive)?.longOrNull ?: throw RefusedException(Refused.MALFORMED)
        val n = try { VideoCrypto.unb64(bind.str("nonce")).also { require(it.size == 16) } } catch (e: Exception) { throw RefusedException(Refused.MALFORMED) }
        if (!Crypto.fingerprint(peerCert).contentEquals(peer)) throw RefusedException(Refused.NOT_FOR_ME)
        if (!VideoCrypto.verify(peerCert, VideoCrypto.bindBlob(room, peer, me, role, ts, n, dtls), VideoCrypto.unb64(bind.str("sig")))) throw RefusedException(Refused.BAD_SIGNATURE)
        if (!replay.fresh(peer + n, ts, now)) replay.refuse(ts, now)
    }
}
