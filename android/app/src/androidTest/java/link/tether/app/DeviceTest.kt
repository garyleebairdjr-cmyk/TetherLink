package link.tether.app

import android.os.Bundle
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.serialization.json.*
import link.tether.protocol.*
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test

/** Run on a real phone. Reports counts only, never message content, and sends nothing. */
class DeviceTest {
    private val ins = InstrumentationRegistry.getInstrumentation()
    private val args = InstrumentationRegistry.getArguments()
    private fun say(s: String) = ins.sendStatus(0, Bundle().apply { putString("stream", "\n  $s") })

    /** Needs the interop server on the computer and `adb reverse`. */
    @Test fun keystoreKeyPairsOverTls() {
        val qr64 = args.getString("qr"); val port = args.getString("port")?.toInt()
        assumeTrue(qr64 != null && port != null)
        val qr = PairQr.parse(String(java.util.Base64.getUrlDecoder().decode(qr64)))
        val key = Keys.device()
        val p = LinkService.dial("127.0.0.1" to port!!, key, qr.fingerprint).use { Pairing.byQr(it, key, qr, "device test") }
        assertEquals("Interop", p.name)
        assertThrows(Exception::class.java) { LinkService.dial("127.0.0.1" to port, key, ByteArray(32)) }
        say("paired with a Keystore key; wrong pin refused")
    }

    @Test fun readsConversations() {
        val m = Messages(ins.targetContext)
        var t0 = System.currentTimeMillis()
        val threads = m.threads().map { it.jsonObject }
        say("threads=${threads.size} groups=${threads.count { it.str("group") == "true" }} smsable=${threads.count { it.str("sms") == "true" }} ms=${System.currentTimeMillis() - t0}")
        t0 = System.currentTimeMillis()
        m.threads()
        say("threads again ms=${System.currentTimeMillis() - t0}")
        val phones = threads.filter { it.str("sms") == "true" && it.str("group") == "false" }
        assertTrue(phones.take(50).all { m.addresses(it.long("id")) == it.strings("addresses") })
        assertTrue(threads.filter { it.str("group") == "true" && it.str("sms") == "false" }.take(10).all { m.addresses(it.long("id")).isEmpty() })
        say("contact names resolved=${phones.count { it.str("title") != it.strings("addresses")[0] }}/${phones.size}")
        t0 = System.currentTimeMillis()
        val b = m.batch(0, 0, "")
        val ms = b["messages"]!!.jsonArray.map { it.jsonObject }
        val rcs = ms.filter { it.str("rcs") == "true" }
        say("first batch=${ms.size} rcs=${rcs.size} rcsWithText=${rcs.count { it.str("body").isNotEmpty() }} " +
            "rcsIncomingWithSender=${rcs.count { it.str("out") == "false" && it.str("sender").isNotEmpty() }}/${rcs.count { it.str("out") == "false" }} ms=${System.currentTimeMillis() - t0}")
        assertTrue(threads.isNotEmpty() && ms.isNotEmpty())
        // Walk the busiest recent conversation's history: no duplicates, no going back in time.
        val top = ms.groupBy { it.long("thread") }.maxByOrNull { it.value.size }!!.key
        val seen = HashSet<String>()
        var before = System.currentTimeMillis() + 1000
        repeat(5) {
            val pg = m.page(top, before, 60)
            val rows = pg["messages"]!!.jsonArray.map { it.jsonObject }
            if (rows.isEmpty()) return@repeat
            rows.forEach { r -> assertTrue("duplicate", seen.add(r.str("kind") + r.long("id"))); assertTrue(r.long("date") < before) }
            before = rows.minOf { it.long("date") }
        }
        val senders = ms.filter { it.long("thread") == top && it.str("out") == "false" }.map { it.str("sender") }.distinct().size
        say("busiest thread: paged=${seen.size} distinctSenders=$senders")
        // Incremental pull from the cursor returns little and makes no progress claim.
        val again = m.batch(b.long("sms"), b.long("mms"), b.str("epoch"))
        say("incremental=${again["messages"]!!.jsonArray.size} more=${again.str("more")} reset=${again.str("reset")}")
        assertEquals("false", again.str("reset"))
        assertEquals("false", again.str("more"))
    }

    /** The bulk contact lookup must agree with Android's own, except where it declines to pick between two contacts. */
    @Test fun contactNamesMatchAndroids() {
        val c = ins.targetContext
        val m = Messages(c)
        val addrs = m.threads().flatMap { it.jsonObject.strings("addresses") }.distinct().filter(Messages::isPhone)
        var same = 0; var declined = 0; var wrong = 0; var extra = 0
        for (a in addrs) {
            val u = android.net.Uri.withAppendedPath(android.provider.ContactsContract.PhoneLookup.CONTENT_FILTER_URI, android.net.Uri.encode(a))
            val theirs = buildSet { c.contentResolver.query(u, arrayOf("display_name"), null, null, null)?.use { while (it.moveToNext()) add(it.getString(0)) } }
            val ours = m.nameOf(a)
            when {
                ours == null && theirs.isEmpty() -> same++
                ours == null -> declined++
                ours in theirs -> same++
                theirs.isEmpty() -> extra++
                else -> wrong++
            }
        }
        say("numbers=${addrs.size} same=$same declined=$declined extra=$extra wrong=$wrong")
        assertEquals(0, wrong)
    }

    /** Reads only, and reports counts only. */
    @Test fun contactBookReadsWithinReason() {
        val c = InstrumentationRegistry.getInstrumentation().targetContext
        val t = System.nanoTime()
        val b = ContactBook(c).list()
        val l = b["contacts"]!!.jsonArray.map { it.jsonObject }
        val ms = (System.nanoTime() - t) / 1_000_000
        fun n(f: (kotlinx.serialization.json.JsonObject) -> Boolean) = l.count(f)
        val photo = l.filter { it["photo"]!!.jsonPrimitive.content.isNotEmpty() }
        val got = photo.take(20).count { ContactBook(c).photo(it["id"]!!.jsonPrimitive.content.toLong()) != null }
        android.util.Log.i("TetherLinkTest", "contacts=${l.size} editable=${n { it["editable"]!!.jsonPrimitive.content == "true" }} withPhone=${n { it["phones"]!!.jsonArray.isNotEmpty() }} " +
            "places=${l.flatMap { c -> c["where"]!!.jsonArray.map { it.jsonObject["label"]!!.jsonPrimitive.content.let { x -> if (x == "Google" || x == "This phone only") x else "app" } }.distinct() }.groupingBy { it }.eachCount()} " +
            "inBoth=${l.count { c -> c["where"]!!.jsonArray.map { it.jsonObject["label"]!!.jsonPrimitive.content }.let { "Google" in it && "This phone only" in it } }} " +
            "accountLabels=${b["accounts"]!!.jsonArray.map { it.jsonObject["label"]!!.jsonPrimitive.content }} " +
            "noRev=${n { it["rev"]!!.jsonPrimitive.content.isEmpty() }} noName=${n { it["name"]!!.jsonPrimitive.content.isEmpty() }} photos=${photo.size} read=$got/${minOf(20, photo.size)} accounts=${b["accounts"]!!.jsonArray.size} bytes=${b.toString().length} ms=$ms")
    }
}
