package link.tether.protocol

import kotlinx.serialization.json.*
import org.bouncycastle.asn1.x500.X500Name
import org.bouncycastle.cert.jcajce.*
import org.bouncycastle.operator.jcajce.JcaContentSignerBuilder
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.Timeout
import java.math.BigInteger
import java.nio.file.Files
import java.security.KeyPairGenerator
import java.security.spec.ECGenParameterSpec
import java.util.Base64
import java.util.Date
import java.util.concurrent.*
import kotlin.concurrent.thread
import kotlin.test.*

/** In memory, for tests. */
class MemPeerStore : PeerStore {
    val list = CopyOnWriteArrayList<PeerContact>()
    val calls = CopyOnWriteArrayList<String>()
    override fun contacts() = list.toList()
    override fun add(cert: ByteArray, name: String, addrs: List<String>, now: Long) {
        val fp = Crypto.fingerprint(cert)
        val old = contact(fp)
        list.removeIf { it.fp.contentEquals(fp) }
        list.add(PeerContact(fp, cert, old?.name ?: name, addrs, old?.verified ?: false, old?.added ?: now))
    }
    private fun change(fp: ByteArray, f: (PeerContact) -> PeerContact) { contact(fp)?.let { c -> list.remove(c); list.add(f(c)) } }
    override fun setAddrs(fp: ByteArray, addrs: List<String>) = change(fp) { it.copy(addrs = addrs) }
    override fun rename(fp: ByteArray, name: String) = change(fp) { it.copy(name = name) }
    override fun setVerified(fp: ByteArray, yes: Boolean) = change(fp) { it.copy(verified = yes) }
    override fun remove(fp: ByteArray) { list.removeIf { it.fp.contentEquals(fp) } }
    override fun log(fp: ByteArray, start: Long, end: Long, dir: String, kind: String, result: String) { calls.add("$dir $kind $result") }
}

fun testKey(): DeviceKey {
    val kp = KeyPairGenerator.getInstance("EC").apply { initialize(ECGenParameterSpec("secp256r1")) }.generateKeyPair()
    val n = X500Name("CN=tetherlink")
    val c = JcaX509v3CertificateBuilder(n, BigInteger.ONE, Date(0), Date(4102444800000), n, kp.public)
        .build(JcaContentSignerBuilder("SHA256withECDSA").build(kp.private))
    return DeviceKey(kp.private, JcaX509CertificateConverter().getCertificate(c))
}

/** The Kotlin video-call signaling (the phone's) against the real Rust core::vlink (the desktop's). */
@Timeout(90)
class PeerInteropTest {
    private val bin = System.getenv("TETHERLINK_VPEER")
    private lateinit var proc: Process
    private val lines = LinkedBlockingQueue<String>()
    private var port = 0
    private lateinit var rustFp: String
    private val events = LinkedBlockingQueue<JsonObject>()
    private val store = MemPeerStore()
    private lateinit var phone: Peers
    private val logs = LogWatch()

    @BeforeTest fun start() {
        assumeTrue(bin != null, "TETHERLINK_VPEER not set")
        proc = ProcessBuilder(bin, Files.createTempDirectory("tlv").toString()).redirectError(ProcessBuilder.Redirect.INHERIT).start()
        thread(isDaemon = true) { proc.inputStream.bufferedReader().forEachLine(lines::add) }
        port = wait("PORT").substringAfter(' ').toInt()
        rustFp = wait("FP ").substringAfter("FP ")
        phone = Peers(testKey(), { "Test phone" }, store, { events.add(it) }, logs.log)
        phone.listen(0)
        phone.addrs = listOf("127.0.0.1:${phone.port}")
    }
    @AfterTest fun stop() {
        if (::proc.isInitialized) proc.destroyForcibly()
        if (::phone.isInitialized) { phone.setSignal(null); phone.close() }
        signalProc?.destroyForcibly()
        logs.assertClean()
    }

    // ---- through the real signaling server (tools/tetherlink-signal) ----
    private var signalProc: Process? = null
    /** Starts the server on a free port and puts both sides on it; returns its address. */
    private fun bothOnServer(): String {
        val bin = System.getenv("TETHERLINK_SIGNAL")
        assumeTrue(bin != null, "TETHERLINK_SIGNAL not set")
        val p = ProcessBuilder(bin, "--listen", "127.0.0.1:0").redirectErrorStream(true).start()
        signalProc = p
        val out = LinkedBlockingQueue<String>()
        thread(isDaemon = true) { p.inputStream.bufferedReader().forEachLine(out::add) }
        var url = ""
        while (url.isEmpty()) { val l = out.poll(15, TimeUnit.SECONDS) ?: fail("the signaling server did not start"); if (l.startsWith("Address for clients: ")) url = l.removePrefix("Address for clients: ").replace("HOST", "127.0.0.1") }
        phone.setSignal(SignalUrl.parse(url))
        cmd("signal $url")
        while (phoneEvent("vsignal").str("state") != "connected") {}
        while (rustEvent("vsignal").str("state") != "connected") {}
        assertTrue(Peers.probeSignal(testKey(), SignalUrl.parse(url)) < 5000, "the test button reaches it")
        return url
    }

    @Test fun a_call_from_the_phone_goes_through_the_signaling_server_only() {
        pairByDesktopLink()
        bothOnServer()
        phone.signalOnly = true
        store.setAddrs(Crypto.unb64x32(rustFp), listOf("127.0.0.1:9")) // no direct way
        val room = phone.call(Crypto.unb64x32(rustFp), "video")
        assertEquals(room, rustEvent("vcall.incoming").str("room"))
        cmd("accept $room")
        phoneEvent("vcall.accepted")
        phone.sendSdp(room, sdp(0xAB))
        assertTrue("AB:AB:AB" in rustEvent("vcall.offer").str("sdp"))
        cmd("sdp $room " + Base64.getEncoder().encodeToString(sdp(0xCD).toByteArray()))
        assertTrue("CD:CD:CD" in phoneEvent("vcall.answer").str("sdp"))
        assertTrue(phone.sendExtra(room, buildJsonObject { put("t", "video.share"); put("state", "on") }))
        assertEquals("on", rustEvent("vcall.share").str("state"))
        phone.hangup(room)
        assertEquals("hangup", rustEvent("vcall.ended").str("reason"))
    }

    @Test fun a_call_from_the_desktop_reaches_the_phone_through_the_signaling_server() {
        pairByDesktopLink()
        bothOnServer()
        cmd("signalonly")
        cmd("call ${Crypto.b64(phone.key.fingerprint)} audio")
        val inc = phoneEvent("vcall.incoming")
        assertEquals("audio", inc.str("kind"))
        phone.decline(inc.str("room"))
        assertEquals("declined", rustEvent("vcall.ended").str("reason"))
    }

    @Test fun a_server_with_another_certificate_is_refused_in_plain_words() {
        val url = SignalUrl.parse(bothOnServer())
        val e = assertFailsWith<ProtocolException> { Peers.probeSignal(testKey(), url.copy(fp = ByteArray(32) { 9 })) }
        assertTrue("different certificate" in e.message!!, e.message)
    }

    @Test fun a_contact_not_on_the_server_is_not_online() {
        pairByDesktopLink()
        bothOnServer()
        cmd("signal none") // the desktop leaves the server
        phone.signalOnly = true
        Thread.sleep(300)
        val e = assertFailsWith<ProtocolException> { phone.call(Crypto.unb64x32(rustFp), "video") }
        assertEquals("not online", e.message)
    }

    private fun cmd(s: String) { proc.outputStream.write("$s\n".toByteArray()); proc.outputStream.flush() }
    private fun wait(has: String): String {
        while (true) { val l = lines.poll(15, TimeUnit.SECONDS) ?: fail("no '$has' from the desktop core"); if (has in l) return l }
    }
    private fun rustEvent(t: String): JsonObject = Json.parseToJsonElement(wait("\"t\":\"$t\"").substringAfter("EVENT ")).jsonObject
    private fun phoneEvent(t: String): JsonObject {
        while (true) { val e = events.poll(15, TimeUnit.SECONDS) ?: fail("no $t on the phone"); if (e.type == t) return e }
    }
    private fun pairByDesktopLink() {
        cmd("link")
        val link = wait("LINK ").substringAfter("LINK ")
        assertEquals("Desktop test", phone.pairQr(link))
        rustEvent("vpair.done")
    }
    /** A minimal offer or answer: only the fingerprint line matters to the signaling. */
    private fun sdp(fpByte: Int) = "v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=-\r\nt=0 0\r\na=fingerprint:sha-256 " +
        (1..32).joinToString(":") { "%02X".format(fpByte) } + "\r\n"

    @Test fun pairing_by_the_desktops_link_adds_both_sides() {
        pairByDesktopLink()
        assertEquals("Desktop test", store.contacts().single().name)
        cmd("contacts")
        val theirs = Json.parseToJsonElement(wait("CONTACTS ").substringAfter("CONTACTS ")).jsonArray.single().jsonObject
        assertEquals("Test phone", theirs.str("name"))
        assertEquals(phone.contacts().single().jsonObject.str("safety"), theirs.str("safety"), "the same safety number on both")
    }

    @Test fun the_desktop_pairs_by_the_phones_link_through_its_tls_server() {
        val link = phone.openPairing()
        cmd("pairlink $link")
        assertEquals("PAIRED Test phone", wait("PAIRED"))
        assertEquals("Desktop test", phoneEvent("vpair.done").str("name"))
    }

    @Test fun code_pairing_shows_the_same_code_on_both() {
        cmd("link") // opens the desktop's window
        wait("LINK ")
        val done = Executors.newSingleThreadExecutor().submit<String> { phone.pairCodeWith("127.0.0.1:$port") }
        val mine = phoneEvent("vpair.code").str("code")
        assertEquals(mine, rustEvent("vpair.code").str("code"))
        phone.answerCode(true)
        cmd("yes")
        assertEquals("Desktop test", done.get(15, TimeUnit.SECONDS))
    }

    @Test fun a_call_from_the_phone_rings_on_the_desktop_and_carries_bound_descriptions() {
        pairByDesktopLink()
        val fp = Crypto.unb64x32(rustFp)
        val room = phone.call(fp, "video")
        assertEquals("ringing", phoneEvent("vcall.progress").let { if (it.str("state") == "ringing") it else phoneEvent("vcall.progress") }.str("state"))
        val inc = rustEvent("vcall.incoming")
        assertEquals(room, inc.str("room"))
        assertEquals("Test phone", inc.str("name"))
        cmd("accept $room")
        assertTrue(phoneEvent("vcall.accepted").str("room") == room)
        phone.sendSdp(room, sdp(0xAB))
        assertTrue("AB:AB:AB" in rustEvent("vcall.offer").str("sdp"), "the desktop checked the phone's binding")
        cmd("sdp $room " + Base64.getEncoder().encodeToString(sdp(0xCD).toByteArray()))
        assertTrue("CD:CD:CD" in phoneEvent("vcall.answer").str("sdp"), "the phone checked the desktop's binding")
        phone.mediaUp(room)
        // Screen sharing states cross both ways, inside the call's encrypted envelopes.
        for (st in listOf("asking", "cancelled", "asking", "on", "off")) {
            assertTrue(phone.sendExtra(room, buildJsonObject { put("t", "video.share"); put("state", st) }))
            assertEquals(st, rustEvent("vcall.share").str("state"))
        }
        for (st in listOf("asking", "on", "paused")) {
            cmd("share $room $st")
            assertEquals(st, phoneEvent("vcall.share").str("state"))
        }
        phone.hangup(room)
        assertEquals("hangup", rustEvent("vcall.ended").str("reason"))
        assertEquals("out video answered", store.calls.single())
    }

    @Test fun a_call_from_the_desktop_rings_on_the_phone_and_can_be_declined() {
        pairByDesktopLink()
        cmd("call ${Crypto.b64(phone.key.fingerprint)} audio")
        val room = wait("ROOM ").substringAfter("ROOM ")
        val inc = phoneEvent("vcall.incoming")
        assertEquals(room, inc.str("room"))
        assertEquals("audio", inc.str("kind"))
        phone.decline(room)
        assertEquals("declined", rustEvent("vcall.ended").str("reason"))
    }

    @Test fun a_stranger_is_never_a_call() {
        // Someone who never paired, but knows the desktop's address and certificate, tries to call.
        pairByDesktopLink()
        val strangerStore = MemPeerStore()
        strangerStore.add(store.contacts().single().cert, "Desktop test", listOf("127.0.0.1:$port"), 0)
        val stranger = Peers(testKey(), { "Stranger" }, strangerStore, {})
        runCatching { stranger.call(Crypto.unb64x32(rustFp), "video") }
        rustEvent("vcall.unknown")
        Thread.sleep(500)
        assertTrue(lines.none { "vcall.incoming" in it }, "nothing rang on the desktop")
        stranger.close()
    }
}
