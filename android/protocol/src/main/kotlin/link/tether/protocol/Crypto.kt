package link.tether.protocol

import java.net.URI
import java.net.URLDecoder
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec

object Crypto {
    fun b64(b: ByteArray): String = Base64.getUrlEncoder().withoutPadding().encodeToString(b)

    fun unb64x32(s: String): ByteArray {
        val b = try { Base64.getUrlDecoder().decode(s) } catch (e: IllegalArgumentException) { throw ProtocolException("bad base64") }
        if (b.size != 32) throw ProtocolException("expected 32 bytes")
        return b
    }

    fun random32() = ByteArray(32).also { SecureRandom().nextBytes(it) }
    fun fingerprint(certDer: ByteArray): ByteArray = sha(certDer)
    fun same(a: ByteArray, b: ByteArray) = MessageDigest.isEqual(a, b)

    fun phoneProof(secret: ByteArray, d: ByteArray, p: ByteArray) = mac(secret, "tl1-qr-phone", d, p)
    fun desktopProof(secret: ByteArray, d: ByteArray, p: ByteArray) = mac(secret, "tl1-qr-desktop", d, p)
    fun commit(nonce: ByteArray) = sha("tl1-commit".toByteArray(), nonce)

    fun code(d: ByteArray, p: ByteArray, nonceD: ByteArray, nonceP: ByteArray): String {
        val h = sha("tl1-code".toByteArray(), d, p, nonceD, nonceP)
        val n = h.take(4).fold(0L) { a, b -> (a shl 8) or (b.toLong() and 0xff) }
        return (n % 1_000_000).toString().padStart(6, '0')
    }

    private fun sha(vararg parts: ByteArray) =
        MessageDigest.getInstance("SHA-256").also { m -> parts.forEach(m::update) }.digest()

    private fun mac(key: ByteArray, label: String, d: ByteArray, p: ByteArray): ByteArray =
        Mac.getInstance("HmacSHA256").run {
            init(SecretKeySpec(key, "HmacSHA256"))
            update(label.toByteArray()); update(d); update(p)
            doFinal()
        }
}

/** What a desktop's QR code says. */
class PairQr(val fingerprint: ByteArray, val secret: ByteArray, val name: String, val addresses: List<Pair<String, Int>>, val bluetooth: String? = null) {
    companion object {
        private val MAC = Regex("([0-9A-F]{2}:){5}[0-9A-F]{2}")
        fun mac(s: String?) = s?.uppercase()?.takeIf(MAC::matches)
        fun parse(text: String): PairQr {
            val uri = try { URI(text.trim()) } catch (e: Exception) { throw ProtocolException("not a Tether Link code") }
            if (uri.scheme != "tetherlink" || uri.host != "pair") throw ProtocolException("not a Tether Link code")
            val q = (uri.rawQuery ?: "").split('&').mapNotNull {
                val i = it.indexOf('=')
                if (i < 0) null else it.substring(0, i) to URLDecoder.decode(it.substring(i + 1), "UTF-8")
            }.toMap()
            if (q["v"] != "1") throw ProtocolException("this code needs a newer app")
            val addrs = (q["a"] ?: "").split(',').mapNotNull { a ->
                val port = a.substringAfterLast(':', "").toIntOrNull() ?: return@mapNotNull null
                if (port !in 1..65535) null else a.substringBeforeLast(':').trim('[', ']') to port
            }
            return PairQr(Crypto.unb64x32(q["fp"] ?: ""), Crypto.unb64x32(q["s"] ?: ""), q["n"] ?: "Computer", addrs, mac(q["b"]))
        }
    }
}
