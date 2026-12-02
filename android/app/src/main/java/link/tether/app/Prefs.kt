package link.tether.app

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import link.tether.protocol.*
import java.math.BigInteger
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.PrivateKey
import java.security.cert.X509Certificate
import java.security.spec.ECGenParameterSpec
import java.util.Date
import javax.security.auth.x500.X500Principal

object Keys {
    private const val ALIAS = "tetherlink-device"

    /** The private key never leaves Android's Keystore. */
    @Synchronized fun device(): DeviceKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        if (!ks.containsAlias(ALIAS)) {
            KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_EC, "AndroidKeyStore").run {
                initialize(
                    KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_SIGN)
                        .setAlgorithmParameterSpec(ECGenParameterSpec("secp256r1"))
                        .setDigests(KeyProperties.DIGEST_NONE, KeyProperties.DIGEST_SHA256)
                        .setCertificateSubject(X500Principal("CN=tetherlink"))
                        .setCertificateSerialNumber(BigInteger.ONE)
                        .setCertificateNotBefore(Date(0))
                        .setCertificateNotAfter(Date(4102444800000))
                        .build()
                )
                generateKeyPair()
            }
        }
        return DeviceKey(ks.getKey(ALIAS, null) as PrivateKey, ks.getCertificate(ALIAS) as X509Certificate)
    }
}

class Prefs(c: Context) {
    private val p = c.getSharedPreferences("link", Context.MODE_PRIVATE)
    private val l = c.getSharedPreferences("ledger", Context.MODE_PRIVATE)

    val fingerprint: ByteArray? get() = p.getString("fp", null)?.let { Crypto.unb64x32(it) }
    val name: String get() = p.getString("name", "") ?: ""
    /** The computer's Bluetooth address, once known. */
    var bluetooth: String?
        get() = p.getString("bt", null)
        set(v) { if (v != null && PairQr.mac(v) != null) p.edit().putString("bt", PairQr.mac(v)).apply() }
    var addresses: List<Pair<String, Int>>
        get() = (p.getString("addrs", "") ?: "").split('\n').mapNotNull { s ->
            s.substringAfterLast(' ', "").toIntOrNull()?.let { s.substringBeforeLast(' ') to it }
        }
        set(v) = p.edit().putString("addrs", v.distinct().take(8).joinToString("\n") { "${it.first} ${it.second}" }).apply()

    fun pair(d: Paired, addrs: List<Pair<String, Int>>) {
        p.edit().putString("fp", Crypto.b64(d.fingerprint)).putString("name", d.name).commit()
        addresses = addrs
    }
    fun unpair() {
        p.edit().clear().commit()
    }

    // commit(), not apply(): the claim must be on disk before anything is sent.
    val ledger = SendLedger(
        { l.getString(it, null) },
        { k, v ->
            val e = l.edit()
            // Forget old results occasionally; ids are random so reuse is not a concern.
            if (l.all.size > 2000) e.clear()
            if (!e.putString(k, v).commit()) error("could not record the send")
        },
    )
}
