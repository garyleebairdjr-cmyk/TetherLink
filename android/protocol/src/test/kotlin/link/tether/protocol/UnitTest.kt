package link.tether.protocol

import kotlinx.serialization.json.*
import java.io.*
import kotlin.test.*

class UnitTest {
    private fun edit(s: String) = ContactEdit.parse(Json.parseToJsonElement(s).jsonObject)
    @Test fun contactEditsAreChecked() {
        val e = edit("""{"id":0,"first":" Ana ","phones":[{"value":"+1 (555) 010-0123","type":"mobile"}],"emails":[]}""")
        assertEquals("Ana", e.first); assertEquals(emptyList(), e.phones[0].ids)
        for (bad in listOf(
            """{"phones":[],"emails":[]}""", """{"first":"A","emails":[]}""", """{"id":-1,"first":"A","phones":[],"emails":[]}""",
            """{"first":"A","phones":[{"value":"call me","type":"mobile"}],"emails":[]}""", """{"first":"A","phones":[{"value":"5550100","type":"zzz"}],"emails":[]}""",
            """{"first":"A","phones":[],"emails":[{"value":"not mail","type":"home"}]}""", """{"first":"${"x".repeat(101)}","phones":[],"emails":[]}""",
        )) assertFailsWith<ContactException>(bad) { edit(bad) }
    }
    @Test fun contactPlanTouchesOnlyWhatChanged() {
        fun v(s: String, vararg ids: Long) = ContactValue(ids.toList(), s, "mobile", "")
        val owned = mapOf(1L to v("111"), 2L to v("222"), 3L to v("222"), 4L to v("444"))
        val p = ContactEdit.plan(owned, listOf(v("111", 1), v("999", 2, 3), v("555")))
        assertEquals(listOf(4L), p.delete)
        assertEquals(listOf(2L, 3L), p.update.map { it.first })
        assertEquals(listOf("555"), p.insert.map { it.value })
        assertFailsWith<ContactException> { ContactEdit.plan(owned, listOf(v("1", 77))) } // a row of someone else
        assertFailsWith<ContactException> { ContactEdit.plan(owned, listOf(v("1", 1), v("2", 1))) }
        val mixed = mapOf(1L to v("111"), 2L to ContactValue(emptyList(), "111", "home", ""))
        assertTrue(ContactEdit.plan(mixed, listOf(v("111", 1, 2))).update.isEmpty())
        assertEquals(ContactEdit.Plan(emptyList(), emptyList(), emptyList()), ContactEdit.plan(owned, listOf(v("111", 1), v("222", 2, 3), v("444", 4))))
    }
    @Test fun contactPictures() {
        fun p(b: ByteArray) = ContactPhoto.parse(buildJsonObject { put("data", java.util.Base64.getEncoder().encodeToString(b)) })
        assertNull(ContactPhoto.parse(buildJsonObject { put("data", "") }))
        assertEquals(4, p(byteArrayOf(-1, -40, -1, 0))!!.size)
        assertFailsWith<ContactException> { p("<svg/>".toByteArray()) }
        assertFailsWith<ContactException> { p(ByteArray(ContactPhoto.MAX + 10) { -1 }) }
        assertFailsWith<ContactException> { ContactPhoto.parse(buildJsonObject { put("data", "%%%") }) }
    }

    @Test fun dialingIsLimitedToPlainNumbers() {
        assertEquals("+15550100123", Dial.clean(" +1 (555) 010-0123 "))
        for (bad in listOf("", "*21*5550100#", "#31#555", "5550100,1", "5550100;1", "mom", "1", "1+2", "++12", "1234567890123456", "٥٥٥٠١٠٠")) assertNull(Dial.clean(bad), bad)
        assertTrue(Dial.emergency("911")); assertFalse(Dial.emergency("9115550100"))
    }

    @Test fun unreachableReasons() {
        val refused = java.net.ConnectException("failed to connect: ECONNREFUSED (Connection refused)")
        val slow = java.net.SocketTimeoutException("timeout")
        fun say(vararg e: Throwable, wifi: Boolean = true, bt: Boolean = true) = Reach.explain("Desk", e.toList(), wifi, bt)
        assertTrue("not open on Desk" in say(slow, refused))
        assertTrue("Cannot reach Desk" in say(slow))
        assertTrue("Cannot reach Desk" in say(java.net.ConnectException("ENETUNREACH (Network is unreachable)")))
        assertTrue("Cannot reach Desk" in say())
        assertTrue("not the copy" in say(javax.net.ssl.SSLHandshakeException("x").apply { initCause(java.security.cert.CertificateException("not the paired computer")) }, refused))
        assertTrue("not on Wi-Fi" in say(slow, wifi = false))
        assertTrue("secure connection" in say(javax.net.ssl.SSLException("pin")))
        assertTrue("Bluetooth is not available" in say(refused, bt = false))
        assertFalse("Bluetooth" in say(refused))
    }

    @Test fun sharedVectors() {
        val v = Json.parseToJsonElement(File("../../testvectors/pairing.json").readText()).jsonObject
        fun g(k: String) = Crypto.unb64x32(v.str(k))
        val (s, d, p) = listOf(g("secret"), g("fpD"), g("fpP"))
        assertEquals(v.str("phoneProof"), Crypto.b64(Crypto.phoneProof(s, d, p)))
        assertEquals(v.str("desktopProof"), Crypto.b64(Crypto.desktopProof(s, d, p)))
        assertEquals(v.str("commit"), Crypto.b64(Crypto.commit(g("nonceP"))))
        assertEquals(v.str("code"), Crypto.code(d, p, g("nonceD"), g("nonceP")))
    }

    @Test fun qrParsing() {
        val z = Crypto.b64(ByteArray(32))
        val q = PairQr.parse("tetherlink://pair?v=1&fp=$z&s=$z&n=G%C3%A4r%20%26&a=10.0.0.2%3A47110%2C%5Bfe80%3A%3A1%5D%3A5%2Cjunk")
        assertEquals("Gär &", q.name)
        assertNull(q.bluetooth)
        assertEquals("AA:BB:CC:DD:EE:0F", PairQr.parse("tetherlink://pair?v=1&fp=$z&s=$z&n=x&a=&b=AA%3ABB%3ACC%3ADD%3AEE%3A0F").let { assertTrue(it.addresses.isEmpty()); it.bluetooth })
        assertNull(PairQr.parse("tetherlink://pair?v=1&fp=$z&s=$z&b=junk").bluetooth)
        assertEquals(listOf("10.0.0.2" to 47110, "fe80::1" to 5), q.addresses)
        for (bad in listOf("", "https://x", "tetherlink://pair?v=2&fp=$z&s=$z", "tetherlink://pair?v=1&fp=AA&s=$z", "tetherlink://other?v=1"))
            assertFailsWith<ProtocolException>(bad) { PairQr.parse(bad) }
    }

    @Test fun frames() {
        val o = ByteArrayOutputStream()
        val m = buildJsonObject { put("t", "x"); put("s", "héllo 👋") }
        Frame.write(o, m)
        assertEquals(m, Frame.read(ByteArrayInputStream(o.toByteArray())))
        for (b in listOf(byteArrayOf(-1, -1, -1, -1), byteArrayOf(0, 0, 0, 9, 123), byteArrayOf(0, 0, 0, 2, 123, 125), byteArrayOf(0, 0, 0, 2, 91, 93)))
            assertFailsWith<IOException> { Frame.read(ByteArrayInputStream(b)) }
    }

    @Test fun ledgerClaimsOnceAndSurvivesRestart() {
        val disk = HashMap<String, String>()
        val a = SendLedger(disk::get) { k, v -> disk[k] = v }
        assertNull(a.result("c"))
        assertTrue(a.claim("c"))
        assertFalse(a.claim("c"))
        // Process died between claiming and finishing.
        val b = SendLedger(disk::get) { k, v -> disk[k] = v }
        assertFalse(b.claim("c"))
        assertEquals("unknown", b.result("c")!!.first)
        b.finish("c", "failed", "a|b")
        assertEquals("failed" to "a|b", b.result("c"))
        assertFalse(b.claim(""))
    }

    private fun inc(thread: Long, body: String, sender: String, date: Long = 1000) = Routes.Incoming(thread, body, date, sender)
    private val names = mapOf("+15550001" to "Mom", "+15550002" to "Dad")

    @Test fun routeMatchesOnlyWhenCertain() {
        val mom = inc(1, "Dinner at 6?", "+15550001")
        assertEquals(1, Routes.match("dinner  at 6?", 1000, "Mom", listOf(mom), names::get))
        // Wrong sender, wrong text, too old, empty.
        assertNull(Routes.match("Dinner at 6?", 1000, "Dad", listOf(mom), names::get))
        assertNull(Routes.match("other", 1000, "Mom", listOf(mom), names::get))
        assertNull(Routes.match("Dinner at 6?", 1000 + Routes.WINDOW_MS + 1, "Mom", listOf(mom), names::get))
        assertNull(Routes.match("", 1000, "Mom", listOf(inc(1, "", "+15550001")), names::get))
    }

    @Test fun routeNeverGuessesBetweenConversations() {
        // Same text from two known people: the name decides.
        val both = listOf(inc(1, "ok", "+15550001"), inc(2, "ok", "+15550002"))
        assertEquals(2, Routes.match("ok", 1000, "Dad", both, names::get))
        // Same person in a one-to-one chat and a group: ambiguous.
        assertNull(Routes.match("ok", 1000, "Mom", listOf(inc(1, "ok", "+15550001"), inc(9, "ok", "+15550001")), names::get))
        // An unknown number could also be shown under that name.
        assertNull(Routes.match("ok", 1000, "Mom", listOf(inc(1, "ok", "+15550001"), inc(3, "ok", "+15559999")), names::get))
        // Two contacts with the same name.
        assertNull(Routes.match("ok", 1000, "Sam", listOf(inc(1, "ok", "a"), inc(2, "ok", "b"))) { "Sam" })
    }

    @Test fun routeMatchesUnsavedNumbersByDigits() {
        val m = listOf(inc(4, "hi", "+15551234567"))
        assertEquals(4, Routes.match("hi", 1000, "(555) 123-4567", m) { null })
        assertNull(Routes.match("hi", 1000, "(555) 123-4568", m) { null })
        assertNull(Routes.match("hi", 1000, "", listOf(inc(4, "hi", ""))) { null })
    }

    @Test fun mmsPdu() {
        val b = MmsPdu.textMessage(listOf("+1 (555) 010-0000", "a@b.c"), "Hi 👋", "T1")
        val hex = b.joinToString("") { "%02x".format(it) }
        assertTrue(hex.startsWith("8c80" + "985431" + "00" + "8d92" + "89018197"), hex)
        val s = String(b, Charsets.ISO_8859_1)
        assertTrue("+15550100000/TYPE=PLMN\u0000" in s && "a@b.c\u0000" in s)
        assertTrue(b.takeLast(7) == "Hi 👋".toByteArray().toList())
        assertFailsWith<IllegalArgumentException> { MmsPdu.textMessage(listOf("group"), "x", "t") }
        fun uv(v: Int) = ByteArrayOutputStream().also { MmsPdu.uintvar(it, v) }.toByteArray().map { it.toInt() and 0xff }
        assertEquals(listOf(0), uv(0)); assertEquals(listOf(0x7f), uv(127))
        assertEquals(listOf(0x81, 0), uv(128)); assertEquals(listOf(0x81, 0x80, 0), uv(16384))
    }
}
