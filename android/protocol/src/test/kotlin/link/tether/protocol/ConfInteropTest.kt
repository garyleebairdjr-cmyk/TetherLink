package link.tether.protocol

import kotlinx.serialization.json.*
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.Timeout
import java.nio.file.Files
import java.util.concurrent.*
import kotlin.concurrent.thread
import kotlin.test.*

/** Group calls between the phone's Kotlin signaling and the desktop's Rust core::vlink. */
@Timeout(120)
class ConfInteropTest {
    private val bin = System.getenv("TETHERLINK_VPEER")
    private lateinit var proc: Process
    private val lines = LinkedBlockingQueue<String>()
    private lateinit var rustFp: String
    private val events = LinkedBlockingQueue<JsonObject>()
    private val store = MemPeerStore()
    private lateinit var phone: Peers
    private val others = mutableListOf<Peers>()

    @BeforeTest fun start() {
        assumeTrue(bin != null, "TETHERLINK_VPEER not set")
        proc = ProcessBuilder(bin, Files.createTempDirectory("tlv").toString()).redirectError(ProcessBuilder.Redirect.INHERIT).start()
        thread(isDaemon = true) { proc.inputStream.bufferedReader().forEachLine(lines::add) }
        wait("PORT")
        rustFp = wait("FP ").substringAfter("FP ")
        phone = peer("Test phone", store, events)
    }
    private val logs = LogWatch()
    @AfterTest fun stop() {
        if (::proc.isInitialized) proc.destroyForcibly()
        sfuProc?.destroyForcibly()
        if (::phone.isInitialized) phone.close()
        others.forEach { it.close() }
        logs.assertClean()
    }
    private fun peer(name: String, st: MemPeerStore, ev: LinkedBlockingQueue<JsonObject>): Peers {
        val p = Peers(testKey(), { name }, st, { ev.add(it) }, logs.log)
        p.listen(0)
        p.addrs = listOf("127.0.0.1:${p.port}")
        return p
    }
    private fun cmd(s: String) { proc.outputStream.write("$s\n".toByteArray()); proc.outputStream.flush() }
    private fun wait(has: String): String {
        while (true) { val l = lines.poll(20, TimeUnit.SECONDS) ?: fail("no '$has' from the desktop core"); if (has in l) return l }
    }
    private fun rustEvent(t: String, f: (JsonObject) -> Boolean = { true }): JsonObject {
        while (true) { val e = Json.parseToJsonElement(wait("\"t\":\"$t\"").substringAfter("EVENT ")).jsonObject; if (f(e)) return e }
    }
    private fun event(q: LinkedBlockingQueue<JsonObject>, t: String, f: (JsonObject) -> Boolean = { true }): JsonObject {
        while (true) { val e = q.poll(20, TimeUnit.SECONDS) ?: fail("no $t"); if (e.type == t && f(e)) return e }
    }
    private fun pairWithDesktop(p: Peers) {
        cmd("link")
        p.pairQr(wait("LINK ").substringAfter("LINK "))
        rustEvent("vpair.done")
    }
    private fun JsonObject.members() = (this["members"] as JsonArray).map { it.jsonObject }
    private fun JsonObject.legs() = (this["legs"] as? JsonObject)?.keys ?: emptySet()

    @Test fun the_desktop_hosts_and_invites_the_phone_with_one_tap() {
        pairWithDesktop(phone)
        cmd("confstart"); wait("CONF ")
        cmd("confinvite ${Crypto.b64(phone.key.fingerprint)}")
        val ring = event(events, "vcall.incoming")
        assertEquals("Desktop test", ring.str("name"))
        assertTrue(ring["conf"] is JsonObject, "the ring says it is a group call")
        assertTrue(phone.accept(ring.str("room"), false))
        val st = event(events, "vconf") { s -> (s["state"] as? JsonObject)?.let { it.members().size == 2 } == true }["state"]!!.jsonObject
        assertEquals(rustFp, st.str("host"))
        assertFalse(st["isHost"]!!.jsonPrimitive.boolean)
        event(events, "vconf") { phone.confKey() != null }
        assertEquals(0, phone.confKey()!!.second, "the phone has the room's key")
        // Chat both ways, inside the leg's envelopes.
        cmd("chat hello from the desktop")
        assertEquals("hello from the desktop", event(events, "vconf.chat").str("text"))
        phone.chat("hello from the phone")
        assertEquals("hello from the phone", rustEvent("vconf.chat").str("text"))
        // The host ends it for everyone.
        cmd("confend")
        assertEquals("ended", event(events, "vconf.ended").str("reason"))
        assertNull(phone.confKey())
    }

    @Test fun a_call_moved_to_a_group_call_server_ends_on_the_phone_with_the_reason() {
        pairWithDesktop(phone)
        cmd("confstart"); wait("CONF ")
        cmd("confinvite ${Crypto.b64(phone.key.fingerprint)}")
        assertTrue(phone.accept(event(events, "vcall.incoming").str("room"), false))
        event(events, "vconf") { phone.confKey() != null }
        cmd("confsfu sfu.example.test:47300/${Crypto.b64(ByteArray(32) { 9 })}")
        assertEquals("SFU", wait("SFU").trim())
        val ended = event(events, "vconf.ended")
        assertEquals("sfu", ended.str("reason"))
        assertTrue("cannot join" in ended.str("words"), ended.str("words"))
        assertNull(phone.confKey())
    }

    private var sfuProc: Process? = null
    /** The real tetherlink-signal with --sfu, on loopback, with a secret made for this run only. */
    private fun startSfu(): Pair<String, String> {
        val bin = System.getenv("TETHERLINK_SIGNAL")
        assumeTrue(bin != null, "TETHERLINK_SIGNAL not set")
        val dir = Files.createTempDirectory("tlsfu")
        val secret = "test-" + Crypto.b64(Crypto.random32())
        val f = dir.resolve("secret"); Files.writeString(f, secret)
        f.toFile().setReadable(false, false); f.toFile().setReadable(true, true)
        val p = ProcessBuilder(bin, "--listen", "127.0.0.1:0", "--name", "127.0.0.1", "--sfu", "--sfu-udp", "127.0.0.1:0", "--sfu-secret-file", f.toString())
            .redirectErrorStream(true).start()
        sfuProc = p
        val out = LinkedBlockingQueue<String>()
        thread(isDaemon = true) { p.inputStream.bufferedReader().forEachLine(out::add) }
        var url = ""
        while (url.isEmpty()) { val l = out.poll(15, TimeUnit.SECONDS) ?: fail("the group-call server did not start"); if (l.startsWith("Address for clients: ")) url = l.removePrefix("Address for clients: ") }
        return url to secret
    }

    @Test fun a_phone_that_can_encrypt_frames_stays_in_a_call_moved_to_the_server() {
        phone.sfuCapable = true
        pairWithDesktop(phone)
        val (url, secret) = startSfu()
        cmd("confstart"); wait("CONF ")
        cmd("confinvite ${Crypto.b64(phone.key.fingerprint)}")
        assertTrue(phone.accept(event(events, "vcall.incoming").str("room"), false))
        event(events, "vconf") { phone.confKey() != null }
        cmd("confsfu $url $secret")
        assertEquals("SFU", wait("SFU").trim())
        // The host's join token arrives; the phone stays in.
        val st = event(events, "vconf") { e -> (e["state"] as? JsonObject)?.let { it.str("mode") == "sfu" && it["sfuReady"]?.jsonPrimitive?.boolean == true } == true }["state"]!!.jsonObject
        assertEquals("sfu", st.str("mode"))
        assertTrue(events.none { it.type == "vconf.ended" }, "not ended")
        // The frame key: index from the epoch, material from the room key (libwebrtc derives the AES key).
        val (index, material) = phone.sfuFrameKey()!!
        assertEquals(phone.confKey()!!.second % 16, index)
        assertEquals(32, material.size)
        // The real server takes the token (a token from anyone else would be refused first) and
        // only then looks at the offer, which here is not a media offer.
        val e = assertFailsWith<ProtocolException> { phone.sfuJoin("v=0\r\n") }
        assertTrue("layout" in (e.message ?: ""), e.message)
        // The room's messages still come over the leg to the host.
        cmd("chat hello through the server's room")
        assertEquals("hello through the server's room", event(events, "vconf.chat").str("text"))
        cmd("confend")
        assertEquals("ended", event(events, "vconf.ended").str("reason"))
        assertNull(phone.sfuFrameKey())
    }

    @Test fun the_phone_hosts_and_the_desktop_joins_with_a_link_through_the_waiting_room() {
        phone.confStart()
        val link = phone.confLink(60)
        cmd("confjoin $link")
        val knock = event(events, "vconf.knock")
        assertEquals("Desktop guest", knock.str("name"))
        assertEquals("waiting", rustEvent("vconf.join") { it.str("state") == "waiting" }.str("state"))
        // Not in until let in.
        assertTrue((phone.confState() as JsonObject).members().none { it.str("fp") == rustFp })
        phone.confAdmit(Crypto.unb64x32(rustFp))
        rustEvent("vconf.join") { it.str("state") == "admitted" }
        val st = rustEvent("vconf") { e -> (e["state"] as? JsonObject)?.let { it.members().size == 2 } == true }["state"]!!.jsonObject
        assertTrue(st.members().single { it.str("fp") == rustFp }["guest"]!!.jsonPrimitive.boolean, "shown as a guest")
        cmd("confkey")
        assertEquals("KEY 0", wait("KEY "))
        // A link that was changed is refused by the desktop before anything is sent.
        val bad = link.replace("x=", "x=1")
        cmd("confjoin $bad")
        assertTrue("damaged" in wait("ERR "))
    }

    @Test fun the_phone_refuses_room_changes_from_anyone_but_the_host() {
        // The phone hosts; a second Kotlin install and the desktop are members. The desktop then
        // sends "end" and "remove" as if it were the host: the other member ignores both.
        val bStore = MemPeerStore(); val bEv = LinkedBlockingQueue<JsonObject>()
        val b = peer("Second phone", bStore, bEv).also { others += it }
        pairWithDesktop(phone)
        b.pairQr(phone.openPairing())
        phone.confStart()
        phone.confInvite(b.key.fingerprint)
        b.accept(event(bEv, "vcall.incoming").str("room"), false)
        phone.confInvite(Crypto.unb64x32(rustFp))
        val ring = rustEvent("vcall.incoming")
        cmd("accept ${ring.str("room")}")
        // The desktop (joined last) sets up its own leg to the second phone, which is not its
        // contact: through the host, still end to end between the two.
        val leg = event(bEv, "vcall.leg") { it.str("fp") == rustFp }
        assertEquals(rustFp, leg.str("fp"))
        val conf = (b.confState() as JsonObject).str("conf")
        cmd("rawbody ${leg.str("room")} {\"t\":\"conf.end\",\"conf\":\"$conf\"}")
        cmd("rawbody ${leg.str("room")} {\"t\":\"conf.remove\",\"conf\":\"$conf\",\"fp\":\"${Crypto.b64(b.key.fingerprint)}\"}")
        wait("RAW true"); wait("RAW true")
        Thread.sleep(500)
        assertNotNull(b.confKey(), "still in the call")
        assertTrue(bEv.none { it.type == "vconf.ended" })
        // The host removes the desktop: the second phone gets a new key, the desktop is out.
        val epoch = b.confKey()!!.second
        phone.confRemove(Crypto.unb64x32(rustFp))
        assertEquals("removed", rustEvent("vconf.ended").str("reason"))
        event(bEv, "vconf") { b.confKey()?.second == epoch + 1 }
        assertEquals(epoch + 1, b.confKey()!!.second, "a new key for those still in")
        cmd("confkey")
        assertEquals("KEY -1", wait("KEY "), "the removed desktop has no key")
    }
}
