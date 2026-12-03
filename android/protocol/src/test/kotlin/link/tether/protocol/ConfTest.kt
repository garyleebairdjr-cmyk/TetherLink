package link.tether.protocol

import kotlinx.serialization.json.*
import kotlin.test.*

/** The group-call room rules on the phone's side (the same as core/src/conf.rs's tests). */
class ConfTest {
    private val now = 1_900_000_000_000L
    private fun member(k: DeviceKey, name: String) = Member(k.fingerprint, k.cert.encoded, name, false, emptyList(), 0)
    private fun knock(guest: DeviceKey, i: Invite, name: String, ts: Long) =
        ConfRules.knockMsg("vc.knock", ConfRules.knockKey(i.key, i.conf, i.inv), VideoCrypto.random(16), i.conf, i.inv, guest.fingerprint, i.host, ts,
            buildJsonObject { put("name", name); put("cert", Crypto.b64(guest.cert.encoded)) })

    @Test fun invite_links_round_trip_and_changed_or_expired_ones_are_refused() {
        val host = testKey()
        val c = Conf.hostNew(member(host, "Host"), ConfMode.MESH)
        val sig = "signal.example.test:47300/" + Crypto.b64(ByteArray(32) { 9 })
        val i = c.makeInvite(now, 3_600_000, sig, listOf("192.0.2.10:47111"))
        val back = Invite.parse(i.link(), now)
        assertContentEquals(i.key, back.key)
        assertEquals(sig, back.signal)
        assertEquals(listOf("192.0.2.10:47111"), back.addrs)
        // One character changed anywhere: refused as damaged.
        val l = i.link()
        for (field in listOf("x=", "a=", "s=", "h=")) {
            val at = l.indexOf(field) + field.length
            val changed = l.substring(0, at) + (if (l[at] == '1') '2' else '1') + l.substring(at + 1)
            val e = assertFailsWith<InviteException> { Invite.parse(changed, now) }
            assertEquals("damaged", e.kind, field)
        }
        assertEquals("expired", assertFailsWith<InviteException> { Invite.parse(l, now + 3_600_001) }.kind)
        assertEquals("notinvite", assertFailsWith<InviteException> { Invite.parse("https://example.com/join", now) }.kind)
        assertEquals("version", assertFailsWith<InviteException> { Invite.parse(l.replace("v=1", "v=2"), now) }.kind)
    }

    @Test fun a_guest_waits_is_admitted_and_a_removed_one_cannot_come_back_and_misses_the_new_key() {
        val host = testKey(); val guest = testKey()
        val c = Conf.hostNew(member(host, "Host"), ConfMode.MESH)
        val i = c.makeInvite(now, 3_600_000, "", listOf("192.0.2.10:47111"))
        val r = Replay()
        val w = c.knock(knock(guest, i, "Guest A", now), guest.fingerprint, r, now)
        assertIs<KnockOutcome.Wait>(w)
        assertEquals("Guest A", c.waiting.single().name)
        assertFalse(c.has(guest.fingerprint), "not in until let in")
        val (m, _) = c.admit(guest.fingerprint)
        assertTrue(m.guest)
        val k0 = c.key!!.copyOf()
        val e0 = c.epoch
        c.remove(guest.fingerprint)
        assertEquals(e0 + 1, c.epoch, "a new key after a removal")
        assertFalse(c.key!!.contentEquals(k0))
        val again = c.knock(knock(guest, i, "Guest A", now + 1000), guest.fingerprint, r, now + 1000)
        assertEquals("The host removed you from this call.", (again as KnockOutcome.Refuse).why)
        // A replayed knock is not even answered.
        val k = knock(testKey().also { }, i, "x", now)
        assertIs<KnockOutcome.Wait>(c.knock(k, Crypto.unb64x32(k.str("from")), r, now))
        assertNull((c.knock(k, Crypto.unb64x32(k.str("from")), r, now) as KnockOutcome.Refuse).key)
    }

    @Test fun only_the_host_may_change_the_room_and_old_keys_are_not_taken_back() {
        val host = testKey(); val me = testKey(); val other = testKey()
        val h = Conf.hostNew(member(host, "Host"), ConfMode.MESH)
        h.addContact(me.fingerprint, me.cert.encoded, "Me", emptyList())
        val c = Conf.joined(h.id, host.fingerprint, me.fingerprint, ConfMode.MESH)
        assertIs<Applied.Roster>(c.apply(host.fingerprint, h.roster()))
        assertIs<Applied.Key>(c.apply(host.fingerprint, h.keyMsg()!!))
        // From anyone but the host: refused, whatever it says.
        for (m in listOf(h.control("conf.end"), h.control("conf.lock", buildJsonObject { put("on", true) }), h.roster()))
            assertEquals(Refused.NOT_FOR_ME, assertFailsWith<RefusedException> { c.apply(other.fingerprint, m) }.why)
        assertFalse(c.ended)
        val old = h.keyMsg()!!
        h.rotate()
        assertIs<Applied.Key>(c.apply(host.fingerprint, h.keyMsg()!!))
        assertEquals(Refused.REPLAYED, assertFailsWith<RefusedException> { c.apply(host.fingerprint, old) }.why)
        assertEquals(1, c.epoch)
        // Another room's message is not for us.
        val elsewhere = Conf.hostNew(member(host, "Host"), ConfMode.MESH)
        assertFailsWith<RefusedException> { c.apply(host.fingerprint, elsewhere.control("conf.end")) }
        assertIs<Applied.Ended>(c.apply(host.fingerprint, h.control("conf.end")))
    }

    @Test fun a_mesh_holds_four_and_a_locked_room_takes_nobody() {
        val c = Conf.hostNew(member(testKey(), "Host"), ConfMode.MESH)
        repeat(3) { val k = testKey(); c.addContact(k.fingerprint, k.cert.encoded, "P$it", emptyList()) }
        val k = testKey()
        assertTrue("4 people" in assertFailsWith<ConfRefused> { c.addContact(k.fingerprint, k.cert.encoded, "Fifth", emptyList()) }.message!!)
        val d = Conf.hostNew(member(testKey(), "Host"), ConfMode.MESH)
        d.locked = true
        val g = testKey()
        val i = d.makeInvite(now, 600_000, "", emptyList())
        val out = d.knock(knock(g, i, "G", now), g.fingerprint, Replay(), now) as KnockOutcome.Refuse
        assertTrue("locked" in out.why)
    }
}
