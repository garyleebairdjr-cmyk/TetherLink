package link.tether.protocol

import kotlinx.serialization.json.*
import org.bouncycastle.asn1.x500.X500Name
import org.bouncycastle.cert.jcajce.*
import org.bouncycastle.operator.jcajce.JcaContentSignerBuilder
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.Timeout
import java.math.BigInteger
import java.net.Socket
import java.nio.file.Files
import java.security.KeyPairGenerator
import java.security.spec.ECGenParameterSpec
import java.util.Date
import java.util.concurrent.*
import kotlin.concurrent.thread
import kotlin.test.*

/** Kotlin phone against the real Rust desktop core. */
@Timeout(90)
class InteropTest {
    private val bin = System.getenv("TETHERLINK_INTEROP")
    private lateinit var proc: Process
    private val lines = LinkedBlockingQueue<String>()
    private var port = 0
    private val me = newKey()

    private fun newKey(): DeviceKey {
        val kp = KeyPairGenerator.getInstance("EC").apply { initialize(ECGenParameterSpec("secp256r1")) }.generateKeyPair()
        val n = X500Name("CN=tetherlink")
        val c = JcaX509v3CertificateBuilder(n, BigInteger.ONE, Date(0), Date(4102444800000), n, kp.public)
            .build(JcaContentSignerBuilder("SHA256withECDSA").build(kp.private))
        return DeviceKey(kp.private, JcaX509CertificateConverter().getCertificate(c))
    }

    @BeforeTest fun start() {
        assumeTrue(bin != null, "TETHERLINK_INTEROP not set")
        proc = ProcessBuilder(bin, Files.createTempDirectory("tl").toString()).redirectError(ProcessBuilder.Redirect.INHERIT).start()
        thread(isDaemon = true) { proc.inputStream.bufferedReader().forEachLine(lines::add) }
        port = wait("PORT").substringAfter(' ').toInt()
    }
    @AfterTest fun stop() { if (::proc.isInitialized) proc.destroyForcibly() }

    private fun cmd(s: String) { proc.outputStream.write("$s\n".toByteArray()); proc.outputStream.flush() }
    private fun wait(has: String): String {
        while (true) { val l = lines.poll(15, TimeUnit.SECONDS) ?: fail("no '$has' from server"); if (has in l) return l }
    }
    private fun open(pin: ByteArray?, key: DeviceKey = me): TlsStream {
        val s = Socket("127.0.0.1", port)
        return TlsStream(s.getInputStream(), s.getOutputStream(), key, pin).also { it.handshake() }
    }
    private fun qr(): PairQr { cmd("pair"); return PairQr.parse(wait("QR ").substringAfter("QR ")) }
    private fun pair(): Paired { val q = qr(); return open(q.fingerprint).use { Pairing.byQr(it, me, q, "Pixel") } }

    private class Fake : PhoneBackend {
        val sent = CopyOnWriteArrayList<String>()
        @Volatile var top = 3
        override fun batch(sms: Long, mms: Long, epoch: String) = buildJsonObject {
            val from = if (epoch == "e1") mms.toInt() else 0
            // Two at a time, to exercise paging.
            val ids = (from + 1..top).take(2)
            putJsonArray("messages") { ids.forEach { add(msg(it)) } }
            put("sms", 0); put("mms", ids.lastOrNull() ?: from); put("epoch", "e1")
            put("more", (ids.lastOrNull() ?: from) < top); put("reset", epoch != "e1")
        }
        fun msg(i: Int) = buildJsonObject {
            put("kind", "mms"); put("id", i); put("thread", 1); put("date", System.currentTimeMillis() - 1000 + i)
            put("body", "m$i 👋"); put("rcs", true); put("sender", "+1555000$i")
        }
        override fun threads() = buildJsonArray { addJsonObject { put("id", 1); put("title", "Family"); put("group", true); put("unread", 2) } }
        override fun page(thread: Long, before: Long, limit: Int) = buildJsonObject { putJsonArray("messages") { add(msg(3)); add(msg(2)) }; put("end", false) }
        override fun part(id: Long, chunk: (ByteArray, Boolean) -> Unit) {
            if (id != 7L) error("none")
            val half = ByteArray(300_000) { 7 }; chunk(half, false); chunk(half, true)
        }
        override fun send(cid: String, thread: Long, addresses: List<String>, text: String, mode: String): Pair<String, String> {
            sent += "$mode:$text"; return "sent" to ""
        }
        override fun notifReply(key: String, text: String) = "handed" to ""
        override fun notifDismiss(key: String) {}
        override fun callAction(action: String): String? = null
        val dialed = CopyOnWriteArrayList<String>()
        override fun recentCalls() = buildJsonArray { addJsonObject { put("id", 1); put("number", "+15550100"); put("name", "Mom"); put("type", "missed") } }
        override fun contacts() = buildJsonArray { addJsonObject { put("name", "Ana"); put("number", "+15550101"); put("label", "Mobile") } }
        override fun dial(number: String): String? { dialed += number; return null }
        override fun current() = listOf(buildJsonObject { put("t", "call"); put("state", "ringing"); put("number", "+1555"); put("name", "Mom") })
    }
    private val disk = ConcurrentHashMap<String, String>()
    private fun session(p: Paired, b: PhoneBackend): Session {
        val s = Session(open(p.fingerprint), "Pixel", b, SendLedger(disk::get) { k, v -> disk[k] = v })
        thread(isDaemon = true) { try { s.loop() } catch (_: Exception) {} }
        return s
    }

    @Test fun qrPairThenSyncSendAndAttachment() {
        val p = pair()
        assertEquals("Interop", p.name)
        val f = Fake()
        val s = session(p, f)
        wait("\"t\":\"threads\""); wait("\"t\":\"call\"")
        eventuallyDump(3)
        cmd("send reply hello there"); wait("\"state\":\"sent\"")
        assertEquals(listOf("reply:hello there"), f.sent.toList())
        cmd("part"); wait("\"t\":\"part\"")
        cmd("page"); wait("\"t\":\"page\"")
        f.top = 4
        s.changed()
        val inc = wait("\"t\":\"incoming\"")
        assertTrue("m4 👋" in inc, inc)
    }
    @Test fun missingPermissionKeepsTheConnection() {
        val p = pair()
        val f = Fake()
        val denied = object : PhoneBackend by f {
            override fun batch(sms: Long, mms: Long, epoch: String): JsonObject = throw SecurityException("no READ_SMS")
            override fun threads(): JsonArray = throw SecurityException("no READ_SMS")
        }
        val s = session(p, denied)
        wait("\"t\":\"call\"") // announced even though texts are not readable
        cmd("send reply still here"); wait("\"state\":\"sent\"")
        assertTrue(s.denied)
        session(p, f); eventuallyDump(3) // after permission is granted and the phone reconnects
    }
    @Test fun speakerToggleReachesPhoneAndReportsBack() {
        val p = pair()
        val seen = CopyOnWriteArrayList<String>()
        session(p, object : PhoneBackend by Fake() {
            override fun callAction(action: String): String? { seen += action; return if (action == "speaker.off") "refused" else null }
            override fun current() = listOf(buildJsonObject { put("t", "call"); put("state", "active"); put("speaker", false) })
        })
        assertTrue("\"speaker\":false" in wait("\"t\":\"call\""))
        cmd("call speaker.on"); assertTrue("\"ok\":true" in wait("call.result"))
        cmd("call speaker.off"); wait("refused")
        assertEquals(listOf("speaker.on", "speaker.off"), seen.toList())
    }
    @Test fun recentCallsContactsAndDialing() {
        val p = pair(); val f = Fake()
        session(p, f); wait("\"t\":\"threads\"")
        cmd("calls true"); wait("\"t\":\"calls\"").let { assertTrue("missed" in it && "Ana" in it, it) }
        cmd("dial a 555-0100"); assertTrue("\"ok\":true" in wait("call.result"))
        cmd("dial a 555-0100") // the same click again: ignored
        cmd("dial b *21*5550100#"); assertTrue("\"ok\":false" in wait("call.result"))
        cmd("dial c 911"); assertTrue("emergency" in wait("call.result"))
        assertEquals(listOf("5550100"), f.dialed.toList())
    }
    @Test fun contactsListSaveDeleteAndPictures() {
        val p = pair(); val saved = CopyOnWriteArrayList<ContactEdit>(); val done = CopyOnWriteArrayList<String>()
        session(p, object : PhoneBackend by Fake() {
            override fun contactBook() = buildJsonObject { putJsonArray("contacts") { repeat(650) { i -> addJsonObject { put("id", i + 1); put("name", "n$i") } } }; putJsonArray("accounts") {}; put("canEdit", true) }
            override fun contactSave(e: ContactEdit): Long { if (e.rev == "old") throw ContactException("changed on the phone"); saved += e; return 42 }
            override fun contactDelete(id: Long, rev: String) { done += "delete $id $rev" }
            override fun contactPhoto(id: Long) = if (id == 1L) byteArrayOf(1, 2, 3) else null
            override fun contactPhotoSet(id: Long, rev: String, jpeg: ByteArray?) { done += "photo ${jpeg?.size}" }
        })
        wait("\"t\":\"threads\"")
        cmd("raw {\"t\":\"contacts.get\"}")
        val sizes = List(3) { Json.parseToJsonElement(wait("\"t\":\"contacts\"").substringAfter("EVENT ")).jsonObject }
        assertEquals(listOf(300, 300, 50), sizes.map { it["contacts"]!!.jsonArray.size }); assertEquals(JsonPrimitive(true), sizes[2]["last"])
        val body = "\"first\":\"Ana\",\"phones\":[],\"emails\":[]"
        cmd("raw {\"t\":\"contact.save\",\"cid\":\"a\",\"id\":0,$body}"); assertTrue("\"id\":42" in wait("contact.result"))
        cmd("raw {\"t\":\"contact.save\",\"cid\":\"a\",\"id\":0,$body}") // the same click again
        cmd("raw {\"t\":\"contact.save\",\"cid\":\"b\",\"id\":5,\"rev\":\"old\",$body}"); wait("contact.result").let { assertTrue("changed on the phone" in it && "\"ok\":false" in it) }
        cmd("raw {\"t\":\"contact.delete\",\"cid\":\"c\",\"id\":7,\"rev\":\"r\"}"); wait("contact.result")
        cmd("raw {\"t\":\"contact.photo.set\",\"cid\":\"d\",\"id\":7,\"rev\":\"r\",\"data\":\"/9j/AA==\"}"); wait("contact.result")
        cmd("raw {\"t\":\"contact.photo.set\",\"cid\":\"e\",\"id\":7,\"rev\":\"r\",\"data\":\"\"}"); wait("contact.result")
        cmd("raw {\"t\":\"contact.photo.get\",\"ids\":[1,2]}"); assertTrue("AQID" in wait("contact.photo\"")); assertTrue("\"data\":\"\"" in wait("contact.photo\""))
        assertEquals(1, saved.size); assertEquals(listOf("delete 7 r", "photo 4", "photo null"), done.toList())
    }
    @Test fun bluetoothPairingRequestReportsBack() {
        val p = pair()
        session(p, object : PhoneBackend by Fake() { override fun btPair(address: String) = if (address == "AA:BB:CC:DD:EE:FF") null else "bad" })
        wait("\"t\":\"threads\"")
        cmd("btpair AA:BB:CC:DD:EE:FF"); assertTrue("\"ok\":true" in wait("bt.result"))
        cmd("btpair junk"); assertTrue("\"ok\":false" in wait("bt.result"))
    }
    @Test fun wrongPinIsReportedAsOtherIdentity() {
        val e = assertFailsWith<java.io.IOException> { open(ByteArray(32)) }
        assertTrue("not the copy" in Reach.explain("Desk", listOf(e), true, true), e.toString())
    }
    @Test fun phoneLearnsNewAddresses() {
        val p = pair(); val got = LinkedBlockingQueue<List<Pair<String, Int>>>()
        session(p, object : PhoneBackend by Fake() { override fun moved(addresses: List<Pair<String, Int>>) { got += addresses } })
        wait("\"t\":\"threads\"")
        cmd("addrs 10.0.0.2:50000"); assertEquals(listOf("10.0.0.2" to 50000), got.poll(10, TimeUnit.SECONDS))
        cmd("addrs junk"); assertNull(got.poll(1, TimeUnit.SECONDS))
    }
    @Test fun callsWithoutPermissionSayWhy() {
        val p = pair()
        session(p, object : PhoneBackend by Fake() { override fun recentCalls(): JsonArray = throw SecurityException() })
        wait("\"t\":\"threads\"")
        cmd("calls true"); wait("\"t\":\"calls\"").let { assertTrue("Allow Calls" in it && "Ana" in it, it) }
    }
    @Test fun reconnectResumes() {
        val p = pair(); val f = Fake()
        session(p, f); eventuallyDump(3)
        f.top = 5
        session(p, f); eventuallyDump(5)
    }
    private fun eventuallyDump(n: Int) {
        repeat(50) {
            cmd("dump")
            if (Json.parseToJsonElement(wait("DUMP ").substringAfter("DUMP ")).jsonArray.size == n) return
            Thread.sleep(100)
        }
        fail("never reached $n messages")
    }
    @Test fun wrongPinRefused() {
        assertFailsWith<java.io.IOException> { open(ByteArray(32)) }
    }
    @Test fun wrongSecretRefused() {
        val q = qr()
        val bad = PairQr(q.fingerprint, ByteArray(32), q.name, q.addresses)
        assertFailsWith<ProtocolException> { open(q.fingerprint).use { Pairing.byQr(it, me, bad, "x") } }
    }
    @Test fun strangerIsToldToPair() {
        val p = pair()
        val s = Session(open(p.fingerprint, newKey()), "Mallory", Fake(), SendLedger({ null }, { _, _ -> }))
        s.loop()
        assertTrue(s.unpaired)
    }
    @Test fun codePairing() {
        val q = qr()
        val p = open(null).use { tls ->
            Pairing.byCode(tls, me, "Pixel") { _, code ->
                val e = wait("pair.code")
                assertTrue("\"code\":\"$code\"" in e, e)
                cmd("yes"); true
            }
        }
        assertContentEquals(q.fingerprint, p.fingerprint)
        session(p, Fake()); wait("\"t\":\"threads\"")
    }
    @Test fun codePairingRejectedOnDesktop() {
        qr()
        assertFailsWith<java.io.IOException> { open(null).use { Pairing.byCode(it, me, "x") { _, _ -> wait("pair.code"); cmd("no"); true } } }
    }
    @Test fun desktopUnpairEndsSession() {
        val p = pair()
        val s = Session(open(p.fingerprint), "Pixel", Fake(), SendLedger(disk::get) { k, v -> disk[k] = v })
        val done = CompletableFuture<Boolean>()
        thread { try { s.loop { cmd("unpair") } } catch (_: Exception) {}; done.complete(s.unpaired) }
        assertTrue(done.get(15, TimeUnit.SECONDS))
    }
    @Test fun trafficIsNotReadable() {
        // A plain socket sees TLS, never JSON.
        Socket("127.0.0.1", port).use { s ->
            s.getOutputStream().write("""{"t":"hello"}""".toByteArray())
            s.soTimeout = 15000
            val b = s.getInputStream().readNBytes(64)
            assertFalse("\"t\"" in String(b, Charsets.ISO_8859_1))
        }
    }
}
