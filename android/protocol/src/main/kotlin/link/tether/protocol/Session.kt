package link.tether.protocol

import kotlinx.serialization.json.*
import java.io.IOException
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong

/**
 * What the phone can do; implemented by the app and by a fake in tests. Called on one worker
 * thread, except that sends and replies, which can wait for the network, use a second one.
 */
interface PhoneBackend {
    fun batch(sms: Long, mms: Long, epoch: String): JsonObject
    fun threads(): JsonArray
    fun page(thread: Long, before: Long, limit: Int): JsonObject
    /** Calls [chunk] for consecutive pieces; throws when the part does not exist. */
    fun part(id: Long, chunk: (ByteArray, last: Boolean) -> Unit)
    /** Sends once. Must not throw for ordinary failures; returns (state, error). */
    fun send(cid: String, thread: Long, addresses: List<String>, text: String, mode: String): Pair<String, String>
    fun notifReply(key: String, text: String): Pair<String, String>
    fun notifDismiss(key: String)
    /** Every notification that can be cleared, as Clear all on the phone does. */
    fun notifDismissAll() {}
    /** Null on success, otherwise a message for the user. */
    fun callAction(action: String): String?
    /** Recent calls, newest first. Throws SecurityException without permission. */
    fun recentCalls(): JsonArray
    fun contacts(): JsonArray
    /** {contacts, accounts, canEdit}. The rest throw [ContactException] with a message for the user. */
    fun contactBook(): JsonObject = throw ContactException("Contacts are not available.")
    fun contactSave(e: ContactEdit): Long = throw ContactException("Contacts are not available.")
    fun contactDelete(id: Long, rev: String) { throw ContactException("Contacts are not available.") }
    fun contactPhoto(id: Long): ByteArray? = null
    fun contactMerge(ids: List<Long>, revs: List<String>): Long = throw ContactException("Contacts are not available.")
    fun contactCopy(id: Long, rev: String, accountType: String?, accountName: String?, move: Boolean): Long = throw ContactException("Contacts are not available.")
    /** Presses the notification's own Mark as read button, if it has one. */
    fun notifMarkRead(key: String) {}
    fun contactPhotoSet(id: Long, rev: String, jpeg: ByteArray?) { throw ContactException("Contacts are not available.") }
    /** Bonds with the computer by Bluetooth; may wait for the user. Null on success. */
    fun btPair(address: String): String? = "Bluetooth pairing is not available on this phone."
    /** Puts a notification on the phone that opens this chat in the texting app. */
    fun openChat(thread: Long) {}
    /** Puts a notification on the phone that opens what this mirrored notification would open. */
    fun notifOpen(key: String) {}
    /** Puts a notification on the phone that opens this computer's Bluetooth settings, for turning on calls. */
    fun btSettings() {}
    /** The computer's Bluetooth address, for call audio setup. */
    fun computer(bluetooth: String) {}
    /** The computer will be reachable at these addresses from now on. */
    fun moved(addresses: List<Pair<String, Int>>) {}
    /** Starts a call to a number accepted by [Dial.clean]. Null on success. */
    fun dial(number: String): String?
    /** Notifications, routes and call state to announce on connect. */
    fun current(): List<JsonObject>
}

/** Remembers each client id before acting on it, so nothing is ever sent twice. */
class SendLedger(private val load: (String) -> String?, private val save: (String, String) -> Unit) {
    /** True exactly once per id. The write happens before the caller may send. */
    @Synchronized fun claim(cid: String): Boolean {
        if (cid.isEmpty() || load(cid) != null) return false
        save(cid, "unknown")
        return true
    }
    @Synchronized fun finish(cid: String, state: String, error: String) = save(cid, "$state|$error")
    /** Null when this id was never claimed, which means it was certainly not sent. */
    fun result(cid: String): Pair<String, String>? = load(cid)?.let { it.substringBefore('|') to it.substringAfter('|', "") }
}

class Session(
    private val tls: TlsStream,
    private val myName: String,
    private val backend: PhoneBackend,
    private val ledger: SendLedger,
) {
    var unpaired = false; private set
    /** Something could not be read because a permission is missing. */
    @Volatile var denied = false; private set
    private val worker = Executors.newSingleThreadExecutor()
    private val sender = Executors.newSingleThreadExecutor()
    private val timer = Executors.newSingleThreadScheduledExecutor()
    private val heard = AtomicLong(System.nanoTime())
    @Volatile private var pulled: Triple<Long, Long, String>? = null

    fun send(v: JsonObject) = synchronized(this) { Frame.write(tls.output, v) }

    /** Queues an announcement; failures end the session through the read loop. */
    fun post(v: () -> JsonObject) = run { send(v()) }

    /** The message database changed: send what is new. */
    fun changed() = run {
        pulled?.let { (s, m, e) -> sendBatch(s, m, e) }
        sendThreads()
    }

    private fun run(f: () -> Unit) = run(worker, f)
    private fun run(on: java.util.concurrent.Executor, f: () -> Unit) {
        try { on.execute {
            try { f() }
            // A permission the user has not granted. Skip this item; the connection itself is fine.
            catch (e: SecurityException) { denied = true }
            catch (e: Exception) { tls.close() }
        } } catch (_: java.util.concurrent.RejectedExecutionException) {}
    }

    /** Blocks until the connection ends. */
    fun loop(onReady: () -> Unit = {}) {
        try {
            send(buildJsonObject { put("t", "hello"); put("v", 1); put("name", myName) })
            val h = Frame.read(tls.input)
            if (h.type == "unpaired") { unpaired = true; return }
            if (h.type != "hello" || h.long("v") != 1L) throw ProtocolException("unsupported computer version")
            onReady()
            run { sendThreads() }
            run { backend.current().forEach(::send) }
            timer.scheduleWithFixedDelay({
                if (System.nanoTime() - heard.get() > 60_000_000_000L) tls.close()
                else run { send(buildJsonObject { put("t", "ping") }) }
            }, 20, 20, TimeUnit.SECONDS)
            while (true) {
                val m = Frame.read(tls.input)
                heard.set(System.nanoTime())
                if (m.type == "unpair") { unpaired = true; return }
                run(if (m.type == "send" || m.type == "notif.reply") sender else worker) { handle(m) }
            }
        } finally {
            worker.shutdownNow(); timer.shutdownNow(); sender.shutdown(); tls.close()
        }
    }

    private fun sendThreads() = send(buildJsonObject { put("t", "sync.threads"); put("threads", backend.threads()) })

    private fun sendBatch(sms: Long, mms: Long, epoch: String) {
        val b = backend.batch(sms, mms, epoch)
        pulled = Triple(b.long("sms"), b.long("mms"), b.str("epoch"))
        send(JsonObject(b + ("t" to JsonPrimitive("sync.batch"))))
    }

    private fun result(cid: String, r: Pair<String, String>) = send(buildJsonObject {
        put("t", "send.result"); put("cid", cid); put("state", r.first); put("error", r.second)
    })

    /** Claims, acts, records. Also used for notification replies. */
    private fun once(cid: String, f: () -> Pair<String, String>) {
        if (!ledger.claim(cid)) return result(cid, ledger.result(cid) ?: ("failed" to "bad id"))
        val r = try { f() } catch (e: Exception) { "unknown" to (e.message ?: "error") }
        ledger.finish(cid, r.first, r.second)
        result(cid, r)
    }

    /** Like [once]: a repeated id never creates a second contact. */
    private fun contact(m: JsonObject, f: () -> Long) {
        val cid = m.str("cid")
        if (!ledger.claim(cid)) return
        var id = 0L
        val err = try { id = f(); "" }
            catch (e: ContactException) { e.message.orEmpty() }
            catch (e: SecurityException) { "Allow Edit contacts in Tether Link on the phone first." }
            catch (e: Exception) { "The phone could not make this change." }
        ledger.finish(cid, if (err.isEmpty()) "sent" else "failed", err)
        send(buildJsonObject { put("t", "contact.result"); put("cid", cid); put("ok", err.isEmpty()); put("error", err); put("id", id) })
    }

    private fun handle(m: JsonObject) {
        when (m.type) {
            "ping" -> send(buildJsonObject { put("t", "pong") })
            "sync.pull" -> sendBatch(m.long("sms"), m.long("mms"), m.str("epoch"))
            "thread.get" -> {
                val p = backend.page(m.long("thread"), m.long("before"), m.long("limit").toInt().coerceIn(1, 200))
                send(JsonObject(p + mapOf("t" to JsonPrimitive("thread.page"),
                    "thread" to JsonPrimitive(m.long("thread")), "before" to JsonPrimitive(m.long("before")))))
            }
            "part.get" -> sendPart(m.long("part"))
            "send" -> once(m.str("cid")) {
                backend.send(m.str("cid"), m.long("thread"), m.strings("addresses"), m.str("text"), m.str("mode"))
            }
            "send.status" -> m.strings("cids").forEach { result(it, ledger.result(it) ?: ("failed" to "The phone never received it")) }
            "notif.reply" -> once(m.str("cid")) { backend.notifReply(m.str("key"), m.str("text")) }
            "notif.dismiss" -> backend.notifDismiss(m.str("key"))
            "notif.dismissAll" -> backend.notifDismissAll()
            "contacts.get" -> {
                val (book, err) = try { backend.contactBook() to "" }
                    catch (e: SecurityException) { null to "Allow Texts and contacts in Tether Link on the phone to see contacts." }
                    catch (e: ContactException) { null to e.message.orEmpty() }
                // In pieces, so a large address book fits the frame limit.
                val pieces = (book?.get("contacts") as? JsonArray).orEmpty().chunked(300).ifEmpty { listOf(emptyList()) }
                pieces.forEachIndexed { i, piece ->
                    send(buildJsonObject {
                        put("t", "contacts"); put("seq", i); put("last", i == pieces.size - 1); put("contacts", JsonArray(piece)); put("error", err)
                        if (i == 0) { put("accounts", book?.get("accounts") ?: JsonArray(emptyList())); put("canEdit", book?.get("canEdit") ?: JsonPrimitive(false)) }
                    })
                }
            }
            "contact.save" -> contact(m) { backend.contactSave(ContactEdit.parse(m)) }
            "contact.delete" -> contact(m) { backend.contactDelete(m.long("id"), m.str("rev")); m.long("id") }
            "contact.merge" -> contact(m) {
                backend.contactMerge((m["ids"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.longOrNull }, m.strings("revs"))
            }
            "contact.copy" -> contact(m) {
                backend.contactCopy(m.long("id"), m.str("rev"), m.str("accountType").ifEmpty { null }, m.str("accountName").ifEmpty { null }, m["move"] == JsonPrimitive(true))
            }
            "notif.markRead" -> backend.notifMarkRead(m.str("key"))
            "contact.photo.set" -> contact(m) { backend.contactPhotoSet(m.long("id"), m.str("rev"), ContactPhoto.parse(m)); m.long("id") }
            "contact.photo.get" -> (m["ids"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.longOrNull }.take(50).forEach { id ->
                val b = try { backend.contactPhoto(id) } catch (e: Exception) { null }
                send(buildJsonObject { put("t", "contact.photo"); put("id", id); put("data", b?.let { java.util.Base64.getEncoder().encodeToString(it) } ?: "") })
            }
            // Waits for the user, so it must not hold up anything else.
            "bt.pair" -> kotlin.concurrent.thread(isDaemon = true) {
                val err = try { backend.btPair(m.str("addr")) } catch (e: Exception) { "The phone could not start Bluetooth pairing." }
                run { send(buildJsonObject { put("t", "bt.result"); put("ok", err == null); put("error", err ?: "") }) }
            }
            "chat.open" -> backend.openChat(m.long("thread"))
            "notif.open" -> backend.notifOpen(m.str("key"))
            "bt.settings" -> backend.btSettings()
            "computer" -> PairQr.mac(m.str("bt"))?.let(backend::computer)
            "addrs" -> m.strings("addrs").take(8).mapNotNull { a ->
                val host = a.substringBeforeLast(':', "")
                a.substringAfterLast(':').toIntOrNull()?.takeIf { host.isNotEmpty() && it in 1..65535 }?.let { host to it }
            }.takeIf { it.isNotEmpty() }?.let(backend::moved)
            "calls.get" -> {
                val calls = try { backend.recentCalls() } catch (e: SecurityException) { null }
                val people = if (m["contacts"] == JsonPrimitive(true)) try { backend.contacts() } catch (e: SecurityException) { null } else JsonArray(emptyList())
                send(buildJsonObject {
                    put("t", "calls"); put("calls", calls ?: JsonArray(emptyList()))
                    if (m["contacts"] == JsonPrimitive(true)) put("contacts", people ?: JsonArray(emptyList()))
                    put("error", when {
                        calls == null -> "Allow Calls in Tether Link on the phone to see recent calls."
                        people == null -> "Allow Texts and contacts in Tether Link on the phone to see contacts."
                        else -> ""
                    })
                })
            }
            // A repeated id is ignored, so one click can never place two calls.
            "call.dial" -> if (ledger.claim(m.str("cid"))) {
                val n = Dial.clean(m.str("number"))
                val err = try {
                    when {
                        n == null -> "That is not a number Tether Link can call."
                        Dial.emergency(n) -> "Dial emergency numbers on the phone itself."
                        else -> backend.dial(n)
                    }
                } catch (e: Exception) { "The phone could not place the call." }
                ledger.finish(m.str("cid"), if (err == null) "handed" else "failed", err ?: "")
                send(buildJsonObject { put("t", "call.result"); put("action", "dial"); put("ok", err == null); put("error", err ?: "") })
            }
            "call.action" -> {
                val a = m.str("action")
                val err = backend.callAction(a)
                send(buildJsonObject { put("t", "call.result"); put("action", a); put("ok", err == null); put("error", err ?: "") })
            }
        }
    }

    private fun sendPart(id: Long) {
        var seq = 0L
        try {
            backend.part(id) { data, last ->
                try {
                    send(buildJsonObject {
                        put("t", "part.data"); put("part", id); put("seq", seq++); put("last", last)
                        put("data", java.util.Base64.getEncoder().encodeToString(data))
                    })
                } catch (e: IOException) { tls.close(); throw e }
            }
        } catch (e: Exception) {
            send(buildJsonObject { put("t", "part.data"); put("part", id); put("error", "Attachment is not available") })
        }
    }
}
