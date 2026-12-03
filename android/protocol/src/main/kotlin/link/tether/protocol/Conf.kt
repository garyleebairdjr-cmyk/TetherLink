package link.tether.protocol

import kotlinx.serialization.json.*
import java.nio.ByteBuffer
import javax.crypto.Cipher
import javax.crypto.Mac
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * Group calls: the Kotlin side of core/src/conf.rs, with the same links, knocks and room rules
 * (docs/PROTOCOL.md, "Group calls"). Nothing here touches the network; [Peers] carries it.
 */
object ConfRules {
    /** A mesh holds this many people at most. */
    const val MESH_MAX = 4
    /** People in one room on a group-call server (core/src/sframe.rs SFU_SEATS). */
    const val SFU_MAX = 8
    /** Frame keys a receiver holds by index (libwebrtc's key ring; core/src/sframe.rs KEY_RING). */
    const val KEY_RING = 16
    const val MESH_WARN = 3
    const val INVITE_MAX_MS = 7L * 24 * 3600 * 1000
    private val INVITE_LABEL = "tl-conf-invite-v1\u0000".toByteArray()
    private val KNOCK_LABEL = "tl-conf-knock-v1\u0000".toByteArray()
    private val MEDIA_LABEL = "tl-conf-media-v1\u0000".toByteArray()

    fun hmac(key: ByteArray, vararg parts: ByteArray): ByteArray =
        Mac.getInstance("HmacSHA256").run { init(SecretKeySpec(key, "HmacSHA256")); parts.forEach { update(it) }; doFinal() }
    /** HKDF-SHA256 with one 32-byte output block (RFC 5869). */
    fun hkdf32(ikm: ByteArray, salt: ByteArray, vararg info: ByteArray): ByteArray {
        val prk = hmac(salt, ikm)
        return hmac(prk, *info, byteArrayOf(1))
    }
    fun knockKey(inviteKey: ByteArray, conf: ByteArray, inv: ByteArray) = hkdf32(inviteKey, conf, KNOCK_LABEL, inv)
    /** The per-frame media key of one epoch (group-call server rooms). */
    fun mediaKey(roomKey: ByteArray, conf: ByteArray, epoch: Int) = hkdf32(roomKey, conf, MEDIA_LABEL, ByteBuffer.allocate(4).putInt(epoch).array())
    internal fun inviteTag(i: Invite): ByteArray {
        val addrs = i.addrs.joinToString(",").toByteArray()
        val sig = i.signal.toByteArray()
        fun be2(n: Int) = byteArrayOf((n shr 8).toByte(), n.toByte())
        return hmac(i.key, INVITE_LABEL, i.conf, i.inv, i.host, ByteBuffer.allocate(8).putLong(i.expires / 1000).array(),
            be2(sig.size), sig, be2(addrs.size), addrs).copyOf(16)
    }
    private fun knockAad(t: String, room: ByteArray, conf: ByteArray, inv: ByteArray, from: ByteArray, to: ByteArray, ts: Long) =
        KNOCK_LABEL + t.toByteArray() + byteArrayOf(0) + room + conf + inv + from + to + ByteBuffer.allocate(8).putLong(ts).array()
    private fun gcm(mode: Int, key: ByteArray, n: ByteArray, aad: ByteArray, data: ByteArray): ByteArray =
        Cipher.getInstance("AES/GCM/NoPadding").run { init(mode, SecretKeySpec(key, "AES"), GCMParameterSpec(128, n)); updateAAD(aad); doFinal(data) }

    /** A knock ("vc.knock", guest to host) or the answer to one ("vc.knock2"). */
    fun knockMsg(t: String, key: ByteArray, room: ByteArray, conf: ByteArray, inv: ByteArray, from: ByteArray, to: ByteArray, ts: Long, body: JsonObject): JsonObject {
        val n = VideoCrypto.random(12)
        val ct = gcm(Cipher.ENCRYPT_MODE, key, n, knockAad(t, room, conf, inv, from, to, ts), body.toString().toByteArray())
        val b = Crypto::b64
        return buildJsonObject {
            put("t", t); put("v", 1); put("room", b(room)); put("conf", b(conf)); put("inv", b(inv)); put("from", b(from)); put("to", b(to))
            put("ts", ts); put("n", b(n)); put("ct", b(ct))
        }
    }
    internal fun knockOpen(k: Knock, key: ByteArray): JsonObject {
        val plain = try { gcm(Cipher.DECRYPT_MODE, key, k.n, knockAad(k.t, k.room, k.conf, k.inv, k.from, k.to, k.ts), k.ct) } catch (e: Exception) { throw RefusedException(Refused.BAD_SIGNATURE) }
        return try { Json.parseToJsonElement(String(plain)).jsonObject } catch (e: Exception) { throw RefusedException(Refused.MALFORMED) }
    }
    fun cleanName(s: String?, empty: String = "Guest") = (s ?: "").filter { !it.isISOControl() }.take(60).trim().ifEmpty { empty }
}

enum class ConfMode(val s: String) { MESH("mesh"), SFU("sfu");
    companion object { fun parse(s: String?) = if (s == "sfu") SFU else MESH }
}

/** Why a link was not accepted, in words for the user. */
class InviteException(val kind: String, words: String) : ProtocolException(words)

/** What an invite link says: `tetherlink://join#v=1&c=&i=&k=&h=&x=&s=&a=&t=`. */
class Invite(val conf: ByteArray, val inv: ByteArray, val key: ByteArray, val host: ByteArray, val expires: Long, val signal: String, val addrs: List<String>) {
    fun link(): String {
        val b = Crypto::b64
        return "tetherlink://join#v=1&c=${b(conf)}&i=${b(inv)}&k=${b(key)}&h=${b(host)}&x=${expires / 1000}&s=${pct(signal)}&a=${pct(addrs.joinToString(","))}&t=${b(ConfRules.inviteTag(this))}"
    }
    companion object {
        val NOT_INVITE = "This is not a Tether Link group call link."
        val VERSION = "This link needs a newer version of Tether Link."
        val DAMAGED = "This link is damaged or was changed. Ask for a new one."
        val EXPIRED = "This link has expired. Ask for a new one."
        private fun pct(s: String) = s.toByteArray().joinToString("") { x ->
            val c = (x.toInt() and 0xff).toChar()
            if (c in 'a'..'z' || c in 'A'..'Z' || c in '0'..'9' || c in "-._~:/[]") c.toString() else "%%%02X".format(x.toInt() and 0xff)
        }
        private fun unpct(s: String): String? {
            val out = java.io.ByteArrayOutputStream()
            var i = 0
            while (i < s.length) {
                if (s[i] == '%') { out.write(s.substring(i + 1, minOf(i + 3, s.length)).takeIf { it.length == 2 }?.toIntOrNull(16) ?: return null); i += 3 }
                else { out.write(s[i].code); i++ }
            }
            return try { java.nio.charset.StandardCharsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(out.toByteArray())).toString() } catch (e: Exception) { null }
        }
        private val ADDR = Regex("""^(\d{1,3}(\.\d{1,3}){3}|\[[0-9a-fA-F:.]+]):\d{1,5}$""")

        fun parse(text: String, now: Long): Invite {
            val t = text.trim()
            if (!t.startsWith("tetherlink://join#")) throw InviteException("notinvite", NOT_INVITE)
            val d = { InviteException("damaged", DAMAGED) }
            val kv = HashMap<String, String>()
            for (p in t.removePrefix("tetherlink://join#").split('&')) {
                val i = p.indexOf('=')
                if (i < 0 || kv.put(p.substring(0, i), p.substring(i + 1)) != null) throw d()
            }
            when (kv["v"]) { "1" -> {}; null -> throw d(); else -> throw InviteException("version", VERSION) }
            fun g(k: String) = kv[k] ?: throw d()
            fun n(k: String, len: Int) = try { VideoCrypto.unb64(g(k)).takeIf { it.size == len } } catch (e: Exception) { null } ?: throw d()
            val addrsS = unpct(g("a")) ?: throw d()
            val addrs = if (addrsS.isEmpty()) emptyList() else addrsS.split(',')
            if (addrs.size > 8 || addrs.any { it.length > 80 || !ADDR.matches(it) }) throw d()
            val signal = unpct(g("s")) ?: throw d()
            if (signal.length > 300 || (signal.isNotEmpty() && runCatching { SignalUrl.parse(signal) }.isFailure)) throw d()
            val secs = g("x").toLongOrNull()?.takeIf { it in 0..Long.MAX_VALUE / 1000 } ?: throw d()
            val inv = Invite(n("c", 16), n("i", 8), n("k", 32), n("h", 32), secs * 1000, signal, addrs)
            if (!Crypto.same(ConfRules.inviteTag(inv), n("t", 16))) throw d()
            if (inv.expires <= now) throw InviteException("expired", EXPIRED)
            return inv
        }
    }
}

/** The clear fields of a knock or its answer. */
class Knock(val t: String, val room: ByteArray, val conf: ByteArray, val inv: ByteArray, val from: ByteArray, val to: ByteArray, val ts: Long, val n: ByteArray, val ct: ByteArray) {
    fun open(key: ByteArray) = ConfRules.knockOpen(this, key)
    fun replayId() = from + n
    companion object {
        fun parse(v: JsonObject): Knock = try {
            if (v.long("v") != 1L) throw ProtocolException("version")
            fun n(k: String, len: Int) = VideoCrypto.unb64(v.str(k)).also { require(it.size == len) }
            val ct = VideoCrypto.unb64(v.str("ct")).also { require(it.size <= 16 * 1024) }
            Knock(v.str("t").also { require(it == "vc.knock" || it == "vc.knock2") }, n("room", 16), n("conf", 16), n("inv", 8), n("from", 32), n("to", 32),
                (v["ts"] as JsonPrimitive).long, n("n", 12), ct)
        } catch (e: Exception) { throw RefusedException(Refused.MALFORMED) }
    }
}

class Member(val fp: ByteArray, val cert: ByteArray, val name: String, val guest: Boolean, val addrs: List<String>, val order: Int) {
    fun json() = buildJsonObject {
        put("fp", Crypto.b64(fp)); put("cert", Crypto.b64(cert)); put("name", name); put("guest", guest)
        put("addrs", JsonArray(addrs.map { JsonPrimitive(it) })); put("order", order)
    }
    companion object {
        fun fromJson(v: JsonObject): Member? = try {
            val cert = VideoCrypto.unb64(v.str("cert"))
            val fp = Crypto.unb64x32(v.str("fp"))
            if (!Crypto.fingerprint(cert).contentEquals(fp) || cert.size > 4096) null
            else Member(fp, cert, ConfRules.cleanName(v.str("name")), (v["guest"] as? JsonPrimitive)?.booleanOrNull == true,
                PeerPairing.cleanAddrs(v.strings("addrs")), (v["order"] as JsonPrimitive).int)
        } catch (e: Exception) { null }
    }
}
class Waiting(val fp: ByteArray, val cert: ByteArray, val name: String, val since: Long, val room: ByteArray, val inv: ByteArray)
private class InviteRec(val key: ByteArray, val expires: Long, var revoked: Boolean = false)

sealed class KnockOutcome {
    class Refuse(val why: String, val key: ByteArray?) : KnockOutcome()
    class Wait(val key: ByteArray) : KnockOutcome()
    class Admit(val key: ByteArray, val member: Member) : KnockOutcome()
}
sealed class Applied {
    class Roster(val joined: List<Member>, val left: List<ByteArray>) : Applied()
    class Key(val epoch: Int) : Applied()
    class Removed(val fp: ByteArray) : Applied()
    object RemovedMe : Applied()
    class Locked(val on: Boolean) : Applied()
    object Ended : Applied()
    object MuteAll : Applied()
    class Mode(val mode: ConfMode) : Applied()
}
/** A host-only change that was refused. */
class ConfRefused(why: String) : Exception(why)

class Conf private constructor(val id: ByteArray, val host: ByteArray, val me: ByteArray, var mode: ConfMode) {
    val members = mutableListOf<Member>()
    val waiting = mutableListOf<Waiting>()
    var locked = false
    var waitingRoom = true
    private val invites = HashMap<String, InviteRec>()
    val removed = mutableListOf<ByteArray>()
    var epoch = 0; private set
    var key: ByteArray? = null; private set
    private var nextOrder = 0
    var ended = false
    var hostLeft = false
    var sfu = ""
    var hostCert: ByteArray? = null

    companion object {
        fun hostNew(me: Member, mode: ConfMode) = Conf(VideoCrypto.random(16), me.fp, me.fp, mode).apply {
            members.add(Member(me.fp, me.cert, me.name, false, me.addrs, 0)); nextOrder = 1; key = Crypto.random32()
        }
        fun joined(id: ByteArray, host: ByteArray, me: ByteArray, mode: ConfMode) = Conf(id, host, me, mode)
        private fun k(b: ByteArray) = Crypto.b64(b)
    }
    val isHost get() = host.contentEquals(me)
    fun member(fp: ByteArray) = members.firstOrNull { it.fp.contentEquals(fp) }
    fun has(fp: ByteArray) = member(fp) != null
    fun certOf(fp: ByteArray): ByteArray? = member(fp)?.cert ?: waiting.firstOrNull { it.fp.contentEquals(fp) }?.cert ?: hostCert?.takeIf { fp.contentEquals(host) }
    fun myOrder() = member(me)?.order
    /** The members this device sets up a leg to: those who joined before it. */
    /** Through a group-call server, members dial nobody: their media goes to the server. */
    fun toDial(): List<Member> { if (mode == ConfMode.SFU) return emptyList(); val mine = myOrder() ?: return emptyList(); return members.filter { !it.fp.contentEquals(me) && it.order < mine } }

    /** null when one more may join, else words why not. */
    fun cannotAdd(): String? = when {
        ended -> "The call has ended."
        locked -> "The call is locked: nobody new can join."
        mode == ConfMode.MESH && members.size >= ConfRules.MESH_MAX -> "A call without a group-call server holds 4 people. Switch to the group-call server to add more."
        mode == ConfMode.SFU && members.size >= ConfRules.SFU_MAX -> "The call is full: the group-call server takes 8 people."
        else -> null
    }
    private fun add(fp: ByteArray, cert: ByteArray, name: String, guest: Boolean, addrs: List<String>): Member {
        member(fp)?.let { return it }
        cannotAdd()?.let { throw ConfRefused(it) }
        val m = Member(fp, cert, name, guest, addrs, nextOrder++)
        removed.removeAll { it.contentEquals(fp) }
        members.add(m)
        return m
    }
    fun addContact(fp: ByteArray, cert: ByteArray, name: String, addrs: List<String>): Member {
        if (!isHost) throw ConfRefused("Only the host can add people.")
        return add(fp, cert, name, false, addrs)
    }

    // ---- invites (host) ----
    fun makeInvite(now: Long, ttlMs: Long, signal: String, addrs: List<String>): Invite {
        val exp = (now + ttlMs.coerceIn(60_000, ConfRules.INVITE_MAX_MS)) / 1000 * 1000
        val i = Invite(id, VideoCrypto.random(8), Crypto.random32(), host, exp, signal, addrs.take(8))
        invites[k(i.inv)] = InviteRec(i.key, i.expires)
        return i
    }
    fun revoke(inv: ByteArray) = invites[k(inv)]?.let { it.revoked = true } != null
    fun revokeAll() = invites.values.forEach { it.revoked = true }
    fun liveInvites(now: Long) = invites.filter { !it.value.revoked && it.value.expires > now }.map { it.key to it.value.expires }
    fun anyInviteKey(inv: ByteArray) = invites[k(inv)]?.let { ConfRules.knockKey(it.key, id, inv) }

    fun knock(v: JsonObject, tlsFp: ByteArray, replay: Replay, now: Long): KnockOutcome {
        val kn = try { Knock.parse(v) } catch (e: Exception) { return KnockOutcome.Refuse("malformed", null) }
        if (kn.t != "vc.knock" || !kn.conf.contentEquals(id) || !kn.to.contentEquals(me) || !kn.from.contentEquals(tlsFp) || !isHost)
            return KnockOutcome.Refuse("not for this call", null)
        val rec = invites[k(kn.inv)] ?: return KnockOutcome.Refuse("no such invite", null)
        val key = ConfRules.knockKey(rec.key, id, kn.inv)
        val body = try { kn.open(key) } catch (e: Exception) { return KnockOutcome.Refuse("wrong invite secret", null) }
        if (!replay.fresh(kn.replayId(), kn.ts, now)) return KnockOutcome.Refuse("stale or replayed", null)
        if (rec.revoked) return KnockOutcome.Refuse("This link was withdrawn by the host.", key)
        if (rec.expires <= now) return KnockOutcome.Refuse("This link has expired. Ask for a new one.", key)
        val cert = try { VideoCrypto.unb64(body.str("cert")) } catch (e: Exception) { null }
        if (cert == null || cert.size >= 4096 || !Crypto.fingerprint(cert).contentEquals(kn.from)) return KnockOutcome.Refuse("certificate does not match", null)
        if (removed.any { it.contentEquals(kn.from) }) return KnockOutcome.Refuse("The host removed you from this call.", key)
        cannotAdd()?.let { return KnockOutcome.Refuse(it, key) }
        val name = ConfRules.cleanName(body.str("name"))
        if (!waitingRoom) return try { KnockOutcome.Admit(key, add(kn.from, cert, name, true, emptyList())) } catch (e: ConfRefused) { KnockOutcome.Refuse(e.message ?: "", key) }
        waiting.removeAll { it.fp.contentEquals(kn.from) }
        waiting.add(Waiting(kn.from, cert, name, now, kn.room, kn.inv))
        return KnockOutcome.Wait(key)
    }
    fun admit(fp: ByteArray): Pair<Member, Waiting> {
        if (!isHost) throw ConfRefused("Only the host can let people in.")
        val w = waiting.firstOrNull { it.fp.contentEquals(fp) } ?: throw ConfRefused("That person is no longer waiting.")
        val m = add(w.fp, w.cert, w.name, true, emptyList())
        waiting.removeAll { it.fp.contentEquals(fp) }
        return m to w
    }
    fun refuseWaiting(fp: ByteArray): Waiting? = waiting.firstOrNull { it.fp.contentEquals(fp) }?.also { waiting.remove(it) }
    fun rotate() { epoch++; key = Crypto.random32() }
    fun left(fp: ByteArray): Boolean {
        val was = has(fp) && !fp.contentEquals(host)
        members.removeAll { it.fp.contentEquals(fp) && !it.fp.contentEquals(host) }
        if (was && isHost) rotate()
        return was
    }
    fun remove(fp: ByteArray) {
        if (!isHost) throw ConfRefused("Only the host can remove people.")
        if (fp.contentEquals(host)) throw ConfRefused("The host cannot remove themselves; leave or end the call instead.")
        if (!has(fp) && waiting.none { it.fp.contentEquals(fp) }) throw ConfRefused("That person is not in the call.")
        waiting.removeAll { it.fp.contentEquals(fp) }
        members.removeAll { it.fp.contentEquals(fp) }
        if (removed.none { it.contentEquals(fp) }) removed.add(fp)
        rotate()
    }

    // ---- what the host sends ----
    fun roster() = buildJsonObject {
        put("t", "conf.roster"); put("conf", k(id)); put("host", k(host)); put("mode", mode.s); put("locked", locked); put("sfu", sfu)
        put("members", JsonArray(members.map { it.json() }))
    }
    fun keyMsg() = key?.let { kk -> buildJsonObject { put("t", "conf.key"); put("conf", k(id)); put("epoch", epoch); put("key", k(kk)) } }
    fun control(t: String, extra: JsonObject = JsonObject(emptyMap())) = JsonObject(mapOf("t" to JsonPrimitive(t), "conf" to JsonPrimitive(k(id))) + extra)

    // ---- what each member accepts: only from the host, for this room ----
    fun apply(from: ByteArray, b: JsonObject): Applied {
        val c = try { VideoCrypto.unb64(b.str("conf")) } catch (e: Exception) { null }
        if (c == null || !c.contentEquals(id)) throw RefusedException(Refused.NOT_FOR_ME)
        if (!from.contentEquals(host) || isHost) throw RefusedException(Refused.NOT_FOR_ME)
        fun bad(): Nothing = throw RefusedException(Refused.MALFORMED)
        return when (b.type) {
            "conf.roster" -> {
                val list = (b["members"] as? JsonArray ?: bad()).take(256).mapNotNull { (it as? JsonObject)?.let(Member::fromJson) }
                if (list.none { it.fp.contentEquals(host) }) bad()
                val joined = list.filter { !has(it.fp) }
                val left = members.filter { m -> list.none { it.fp.contentEquals(m.fp) } }.map { it.fp }
                members.clear(); members.addAll(list)
                locked = (b["locked"] as? JsonPrimitive)?.booleanOrNull == true
                mode = ConfMode.parse(b.str("mode"))
                sfu = b.str("sfu").take(300)
                Applied.Roster(joined, left)
            }
            "conf.key" -> {
                val e = (b["epoch"] as? JsonPrimitive)?.longOrNull?.toInt() ?: bad()
                val kk = try { Crypto.unb64x32(b.str("key")) } catch (x: Exception) { bad() }
                val cur = key
                if (cur != null && e == epoch && cur.contentEquals(kk)) return Applied.Key(e)
                if (cur != null && e <= epoch) throw RefusedException(Refused.REPLAYED)
                epoch = e; key = kk
                Applied.Key(e)
            }
            "conf.remove" -> {
                val fp = try { Crypto.unb64x32(b.str("fp")) } catch (x: Exception) { bad() }
                if (fp.contentEquals(me)) { ended = true; Applied.RemovedMe }
                else { members.removeAll { it.fp.contentEquals(fp) }; Applied.Removed(fp) }
            }
            "conf.lock" -> { locked = (b["on"] as? JsonPrimitive)?.booleanOrNull == true; Applied.Locked(locked) }
            "conf.end" -> { ended = true; Applied.Ended }
            "conf.muteall" -> Applied.MuteAll
            "conf.mode" -> { mode = ConfMode.parse(b.str("mode")); sfu = b.str("sfu").take(300); Applied.Mode(mode) }
            else -> bad()
        }
    }

    /** The screen's view: no keys, no certificates. */
    fun state(now: Long) = buildJsonObject {
        put("conf", k(id)); put("host", k(host)); put("me", k(me)); put("isHost", isHost); put("mode", mode.s); put("locked", locked)
        put("waitingRoom", waitingRoom); put("epoch", epoch); put("ended", ended); put("hostLeft", hostLeft); put("sfu", sfu)
        put("max", if (mode == ConfMode.MESH) ConfRules.MESH_MAX else ConfRules.SFU_MAX); put("warnAt", ConfRules.MESH_WARN)
        put("members", JsonArray(members.map { m -> buildJsonObject {
            put("fp", k(m.fp)); put("name", m.name); put("guest", m.guest); put("host", m.fp.contentEquals(host)); put("me", m.fp.contentEquals(me)); put("order", m.order)
        } }))
        put("waiting", JsonArray(waiting.map { w -> buildJsonObject { put("fp", k(w.fp)); put("name", w.name); put("since", w.since) } }))
        put("invites", JsonArray(liveInvites(now).map { (i, x) -> buildJsonObject { put("id", i); put("expires", x) } }))
    }
}
