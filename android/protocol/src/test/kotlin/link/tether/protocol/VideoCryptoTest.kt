package link.tether.protocol

import kotlinx.serialization.json.*
import java.io.File
import java.security.KeyFactory
import java.security.PrivateKey
import java.security.spec.PKCS8EncodedKeySpec
import kotlin.test.*

/** The same vectors as core/src/peer.rs, so the phone and the computer agree byte for byte. */
class VideoCryptoTest {
    private val v = Json.parseToJsonElement(File("../../testvectors/video-v1.json").readText()).jsonObject
    private fun d(o: JsonObject, k: String) = VideoCrypto.unb64(o.str(k))
    private fun priv(b: ByteArray): PrivateKey = KeyFactory.getInstance("EC").generatePrivate(PKCS8EncodedKeySpec(b))
    private fun dev(k: String, c: String) = DeviceKey(priv(d(v, k)), VideoCrypto.cert(d(v, c)))
    private val h = v["handshake"]!!.jsonObject
    private val room = d(v, "room")
    private val fa = d(v, "fpA"); private val fb = d(v, "fpB")

    @Test fun handshakeVectors() {
        val ts = v.long("ts")
        assertContentEquals(fa, Crypto.fingerprint(d(v, "certA")))
        val ea = d(h, "ephA"); val eb = d(h, "ephB")
        assertContentEquals(d(h, "blobA"), VideoCrypto.hsBlob(room, fa, fb, 0, ts, ea, ByteArray(65)))
        assertContentEquals(d(h, "blobB"), VideoCrypto.hsBlob(room, fb, fa, 1, h.long("tsB"), eb, ea))
        assertTrue(VideoCrypto.verify(d(v, "certA"), d(h, "blobA"), d(h, "sigA")))
        assertTrue(VideoCrypto.verify(d(v, "certB"), d(h, "blobB"), d(h, "sigB")))
        assertFalse(VideoCrypto.verify(d(v, "certB"), d(h, "blobA"), d(h, "sigA")))
        val z = VideoCrypto.ecdh(priv(d(h, "ephA_pkcs8")), eb)
        assertContentEquals(d(h, "ecdh"), z)
        assertContentEquals(z, VideoCrypto.ecdh(priv(d(h, "ephB_pkcs8")), ea))
        val (ab, ba) = VideoCrypto.derive(z, room, fa, fb, ea, eb)
        assertContentEquals(d(h, "keyAB"), ab); assertContentEquals(d(h, "keyBA"), ba)
        assertContentEquals(ea, VideoCrypto.point(VideoCrypto.publicKey(ea) as java.security.interfaces.ECPublicKey))
    }

    @Test fun envelopeVectors() {
        val e = v["envelope"]!!.jsonObject
        val k = d(h, "keyAB"); val seq = e.long("seq")
        assertContentEquals(d(e, "header"), VideoCrypto.envHeader(fa, fb, room, seq))
        assertContentEquals(d(e, "ciphertext"), VideoCrypto.seal(k, fa, fb, room, seq, e.str("plaintext").toByteArray()))
        assertEquals(e.str("plaintext"), VideoCrypto.open(k, fa, fb, room, seq, d(e, "ciphertext"))!!.decodeToString())
        assertNull(VideoCrypto.open(k, fa, fb, room, seq, d(e, "tamperedCiphertext")))
        assertNull(VideoCrypto.open(k, fa, fb, room, seq + 1, d(e, "ciphertext")))
    }

    @Test fun bindingAndSafetyVectors() {
        val b = v["bind"]!!.jsonObject
        val blob = VideoCrypto.bindBlob(room, fa, fb, 0, b.long("ts"), d(b, "nonce"), b.str("dtls"))
        assertContentEquals(d(b, "blob"), blob)
        assertTrue(VideoCrypto.verify(d(v, "certA"), blob, d(b, "sig")))
        assertEquals(v.str("safetyNumber"), VideoCrypto.safetyNumber(fa, fb).replace(" ", ""))
        assertEquals(VideoCrypto.safetyNumber(fa, fb), VideoCrypto.safetyNumber(fb, fa))
        assertEquals("ABAB ABAB ABAB ABAB", VideoCrypto.shortFp(ByteArray(32) { 0xAB.toByte() }))
    }

    @Test fun fullSetupAndEveryRefusal() {
        val a = dev("keyA_pkcs8", "certA"); val b = dev("keyB_pkcs8", "certB")
        val certA = d(v, "certA"); val certB = d(v, "certB")
        val now = 1_800_000_000_000L
        val ra = Replay(); val rb = Replay()
        val st = Started.start(a, fb, now = now)
        assertEquals(Refused.NOT_FOR_ME, assertFailsWith<RefusedException> { VideoHandshake.accept(b, st.hello, certB, rb, now) }.why)
        val forged = JsonObject(st.hello + ("ts" to JsonPrimitive(now + 1)))
        assertEquals(Refused.BAD_SIGNATURE, assertFailsWith<RefusedException> { VideoHandshake.accept(b, forged, certA, rb, now) }.why)
        assertEquals(Refused.STALE, assertFailsWith<RefusedException> { VideoHandshake.accept(b, st.hello, certA, Replay(), now + VideoCrypto.SKEW_MS + 1) }.why)
        val (cb, reply) = VideoHandshake.accept(b, st.hello, certA, rb, now)
        assertEquals(Refused.REPLAYED, assertFailsWith<RefusedException> { VideoHandshake.accept(b, st.hello, certA, rb, now) }.why)
        val ca = st.finish(reply, certB, ra, now)

        val env = ca.seal(buildJsonObject { put("t", "video.ring") })
        assertEquals("video.ring", cb.open(env).type)
        assertEquals(Refused.REPLAYED, assertFailsWith<RefusedException> { cb.open(env) }.why)
        val bad = JsonObject(ca.seal(buildJsonObject { put("t", "x") }).let { it + ("ct" to JsonPrimitive(Crypto.b64(ByteArray(40)))) })
        assertEquals(Refused.BAD_SIGNATURE, assertFailsWith<RefusedException> { cb.open(bad) }.why)
        assertEquals("video.accept", ca.open(cb.seal(buildJsonObject { put("t", "video.accept") })).type)

        // Envelopes that overtake each other are all opened, each once; none older than the window. As peer.rs.
        fun n(x: Int) = buildJsonObject { put("n", x) }
        fun JsonObject.n() = (this["n"] as JsonPrimitive).content.toInt()
        val (e1, e2, e3) = Triple(ca.seal(n(1)), ca.seal(n(2)), ca.seal(n(3)))
        assertEquals(3, cb.open(e3).n())
        assertEquals(1, cb.open(e1).n(), "a late one still opens")
        assertEquals(Refused.REPLAYED, assertFailsWith<RefusedException> { cb.open(e1) }.why)
        assertEquals(Refused.REPLAYED, assertFailsWith<RefusedException> { cb.open(e3) }.why)
        assertEquals(2, cb.open(e2).n())
        val old = ca.seal(n(0))
        repeat(Channel.WINDOW.toInt()) { ca.seal(n(9)) }
        assertEquals(9, cb.open(ca.seal(n(9))).n())
        assertEquals(Refused.REPLAYED, assertFailsWith<RefusedException> { cb.open(old) }.why, "older than the window")
        val forgedEnv = JsonObject(ca.seal(n(5)).let { it + ("ct" to JsonPrimitive(Crypto.b64(ByteArray(40)))) })
        val real = ca.seal(n(7))
        assertEquals(Refused.BAD_SIGNATURE, assertFailsWith<RefusedException> { cb.open(forgedEnv) }.why)
        assertEquals(7, cb.open(real).n(), "a forged envelope does not use up its number")

        val sdp = "v=0\r\na=fingerprint:sha-256 AA:BB\r\nm=video\r\na=fingerprint:sha-256 aa:bb\r\n"
        val bind = cb.bind(b, 1, sdp, now)
        assertEquals(Refused.BAD_SIGNATURE, assertFailsWith<RefusedException> { ca.checkBind(certB, 0, sdp, bind, ra, now) }.why)
        assertEquals(Refused.BAD_SIGNATURE, assertFailsWith<RefusedException> { ca.checkBind(certB, 1, sdp.replace("BB", "CC").replace("bb", "cc"), bind, ra, now) }.why)
        assertEquals(Refused.NOT_FOR_ME, assertFailsWith<RefusedException> { ca.checkBind(certA, 1, sdp, bind, ra, now) }.why)
        ca.checkBind(certB, 1, sdp, bind, ra, now)
        assertEquals(Refused.REPLAYED, assertFailsWith<RefusedException> { ca.checkBind(certB, 1, sdp, bind, ra, now) }.why)
        assertNull(VideoCrypto.sdpFingerprint("a=fingerprint:sha-256 AA\na=fingerprint:sha-256 BB"))
    }
}
