package link.tether.protocol

import kotlinx.serialization.json.*

class Paired(val fingerprint: ByteArray, val name: String)

object Pairing {
    /** [tls] must have been opened with the QR's fingerprint as its pin. */
    fun byQr(tls: TlsStream, me: DeviceKey, qr: PairQr, myName: String): Paired {
        if (!Crypto.same(tls.peer, qr.fingerprint)) throw ProtocolException("not the computer in the code")
        Frame.write(tls.output, buildJsonObject {
            put("t", "pair.qr"); put("name", myName)
            put("proof", Crypto.b64(Crypto.phoneProof(qr.secret, qr.fingerprint, me.fingerprint)))
        })
        val r = Frame.read(tls.input)
        if (r.type != "pair.ok") throw ProtocolException("The computer refused. Open a new code and try again.")
        val want = Crypto.desktopProof(qr.secret, qr.fingerprint, me.fingerprint)
        if (!Crypto.same(want, Crypto.unb64x32(r.str("proof")))) throw ProtocolException("wrong proof from computer")
        return Paired(qr.fingerprint, r.str("name").ifEmpty { qr.name })
    }

    /** [ask] shows the code and blocks until the user answers. */
    fun byCode(tls: TlsStream, me: DeviceKey, myName: String, ask: (name: String, code: String) -> Boolean): Paired {
        val nonce = Crypto.random32()
        Frame.write(tls.output, buildJsonObject {
            put("t", "pair.code"); put("name", myName); put("commit", Crypto.b64(Crypto.commit(nonce)))
        })
        val r = Frame.read(tls.input)
        if (r.type != "pair.nonce") throw ProtocolException("Pairing is not open on the computer.")
        val theirs = Crypto.unb64x32(r.str("nonce"))
        Frame.write(tls.output, buildJsonObject { put("t", "pair.reveal"); put("nonce", Crypto.b64(nonce)) })
        if (!ask(r.str("name"), Crypto.code(tls.peer, me.fingerprint, theirs, nonce))) throw ProtocolException("Cancelled")
        Frame.write(tls.output, buildJsonObject { put("t", "pair.confirm") })
        if (Frame.read(tls.input).type != "pair.confirm") throw ProtocolException("The computer did not confirm.")
        // Both confirmed; the desktop says when it has stored us.
        if (Frame.read(tls.input).type != "pair.done") throw ProtocolException("Pairing did not finish.")
        return Paired(tls.peer, r.str("name").ifEmpty { "Computer" })
    }
}
