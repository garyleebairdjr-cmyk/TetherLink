package link.tether.protocol

import kotlin.test.*

class SignalUrlTest {
    @Test fun addresses_as_the_server_prints_them() {
        val fp = ByteArray(32) { 7 }
        val u = SignalUrl.parse("signal.example.test:4000/${Crypto.b64(fp)}")
        assertEquals("signal.example.test" to 4000, u.host to u.port)
        assertContentEquals(fp, u.fp)
        assertEquals(47300, SignalUrl.parse(" tls://203.0.113.5/${Crypto.b64(fp)} ").port)
        assertEquals(u, SignalUrl.parse(u.toString()))
        assertFailsWith<ProtocolException> { SignalUrl.parse("signal.example.test:4000") }
        assertFailsWith<ProtocolException> { SignalUrl.parse("signal.example.test/abc") }
    }
    @Test fun local_addresses() {
        for (a in listOf("192.168.1.4:47111", "10.0.0.2:1", "127.0.0.1:5", "100.64.1.1:9", "[fe80::1]:4", "[fd00::2]:4")) assertTrue(isLocalAddr(a), a)
        for (a in listOf("203.0.113.4:47111", "[2001:db8::1]:4", "laptop.example.test:47111")) assertFalse(isLocalAddr(a), a)
    }
    @Test fun the_test_button_says_plainly_what_is_wrong() {
        val fp = ByteArray(32) { 7 }
        val closed = assertFailsWith<ProtocolException> { Peers.probeSignal(testKey(), SignalUrl("127.0.0.1", 9, fp)) }
        assertTrue("nothing answers" in closed.message!!, closed.message)
        val unknown = assertFailsWith<ProtocolException> { Peers.probeSignal(testKey(), SignalUrl("signal.invalid", 47300, fp)) }
        assertTrue("name was not found" in unknown.message!!, unknown.message)
    }
    @Test fun pairing_with_an_address_where_nothing_answers_says_so() {
        val p = Peers(testKey(), { "Test phone" }, MemPeerStore(), {})
        val e = assertFailsWith<ProtocolException> { p.pairCodeWith("127.0.0.1:9") }
        assertTrue(e.message!!.startsWith("Nothing answers at that address"), e.message)
        p.close()
    }
}
