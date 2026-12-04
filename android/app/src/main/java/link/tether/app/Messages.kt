package link.tether.app

import android.content.Context
import android.database.Cursor
import android.net.Uri
import android.provider.CallLog
import android.provider.ContactsContract
import android.provider.Telephony
import android.telephony.PhoneNumberUtils
import kotlinx.serialization.json.*
import link.tether.protocol.Routes
import java.util.concurrent.ConcurrentHashMap

/** Reads Android's message database, including RCS chats that Google Messages copies there. */
class Messages(private val c: Context) {
    private val groupMembers = ConcurrentHashMap<Long, Pair<Long, List<String>>>()

    private fun <T> query(uri: Uri, cols: Array<String>, sel: String? = null, order: String? = null, each: (Cursor) -> T): List<T> =
        c.contentResolver.query(uri, cols, sel, null, order)?.use { cur ->
            buildList { while (cur.moveToNext()) add(each(cur)) }
        } ?: emptyList()

    private fun max(uri: Uri) = query(uri, arrayOf("_id"), null, "_id DESC LIMIT 1") { it.getLong(0) }.firstOrNull() ?: 0

    /** Changes when the database is replaced (reset, restore to another phone). */
    private val epoch: String by lazy {
        val p = c.getSharedPreferences("link", Context.MODE_PRIVATE)
        p.getString("epoch", null) ?: java.util.UUID.randomUUID().toString().also { p.edit().putString("epoch", it).commit() }
    }

    private class Row(val kind: String, val id: Long, val thread: Long, val date: Long, val json: JsonObject, val sender: String, val body: String, val out: Boolean)

    private fun sms(sel: String, order: String): List<Row> = query(
        SMS, arrayOf("_id", "thread_id", "date", "type", "address", "body", "read"), "($sel) AND type IN (1,2,4,5,6)", order
    ) {
        val type = it.getInt(3)
        val out = type != 1
        val addr = it.getString(4) ?: ""
        row("sms", it.getLong(0), it.getLong(1), it.getLong(2), out, if (out) "" else addr, it.getString(5) ?: "",
            false, it.getInt(6) != 0, when (type) { 4, 6 -> "sending"; 5 -> "failed"; else -> "" }, emptyList())
    }

    private class Head(val id: Long, val thread: Long, val date: Long, val box: Int, val read: Boolean, val tr: String)

    private fun mms(sel: String, order: String): List<Row> {
        val heads = query(MMS, arrayOf("_id", "thread_id", "date", "msg_box", "read", "tr_id"),
            "($sel) AND msg_box IN (1,2,4,5) AND m_type IN (128,132)", order) {
            Head(it.getLong(0), it.getLong(1), it.getLong(2) * 1000, it.getInt(3), it.getInt(4) != 0, it.getString(5) ?: "")
        }
        if (heads.isEmpty()) return emptyList()
        val text = HashMap<Long, StringBuilder>()
        val files = HashMap<Long, MutableList<JsonObject>>()
        heads.chunked(200).forEach { chunk ->
            query(PART, arrayOf("_id", "mid", "ct", "text", "cl", "name"), "mid IN (${chunk.joinToString(",") { it.id.toString() }})", "seq, _id") {
                val mid = it.getLong(1)
                val ct = (it.getString(2) ?: "").lowercase()
                when {
                    ct == "text/plain" -> it.getString(3)?.let { t -> text.getOrPut(mid) { StringBuilder() }.run { if (isNotEmpty()) append('\n'); append(t) } }
                    ct == "application/smil" -> {}
                    else -> files.getOrPut(mid) { mutableListOf() }.add(buildJsonObject {
                        put("id", it.getLong(0)); put("mime", ct); put("name", it.getString(5) ?: it.getString(4) ?: "attachment")
                    })
                }
            }
        }
        return heads.map { h ->
            val out = h.box != 1
            row("mms", h.id, h.thread, h.date, out, if (out) "" else sender(h.id), text[h.id]?.toString() ?: "",
                h.tr.startsWith("proto:"), h.read, when (h.box) { 4 -> "sending"; 5 -> "failed"; else -> "" }, files[h.id] ?: emptyList())
        }
    }

    /** Per-message sender: in group RCS the thread itself has only a synthetic recipient. */
    private fun sender(mid: Long) =
        query(Uri.parse("content://mms/$mid/addr"), arrayOf("address"), "type=137") { it.getString(0) ?: "" }
            .firstOrNull { it != "insert-address-token" } ?: ""

    private fun row(kind: String, id: Long, thread: Long, date: Long, out: Boolean, sender: String, body: String,
                    rcs: Boolean, read: Boolean, status: String, parts: List<JsonObject>): Row {
        val j = buildJsonObject {
            put("kind", kind); put("id", id); put("thread", thread); put("date", date); put("out", out)
            put("sender", if (sender.isEmpty()) "" else nameOf(sender) ?: sender)
            put("body", body); put("rcs", rcs); put("read", read); put("status", status); put("parts", JsonArray(parts))
        }
        return Row(kind, id, thread, date, j, sender, body, out)
    }

    /** New rows after the cursors. The first pull takes the last month; older history is paged on demand. */
    fun batch(sms: Long, mms: Long, theirEpoch: String): JsonObject {
        val (maxS, maxM) = max(SMS) to max(MMS)
        // A lower maximum alone is normal (the newest message was deleted), so only the epoch resets.
        val reset = theirEpoch != epoch
        if (reset || (sms == 0L && mms == 0L)) {
            val since = System.currentTimeMillis() - 30L * 24 * 3600 * 1000
            val s = sms("date>$since", "date DESC LIMIT 500")
            val m = mms("date>${since / 1000}", "date DESC LIMIT 500")
            return result(fit(s + m).rows, maxS, maxM, false, reset)
        }
        // Rows are re-read slightly behind the cursor: an outgoing row's status, or an MMS whose
        // parts were still being written, changes after it was first seen.
        val s = sms("_id>${(minOf(sms, maxS) - BACK).coerceAtLeast(0)}", "_id ASC LIMIT $BATCH")
        val m = mms("_id>${(minOf(mms, maxM) - BACK).coerceAtLeast(0)}", "_id ASC LIMIT $BATCH")
        val f = fit(s + m)
        val topS = f.rows.filter { it.kind == "sms" }.maxOfOrNull { it.id } ?: sms
        val topM = f.rows.filter { it.kind == "mms" }.maxOfOrNull { it.id } ?: mms
        val more = f.cut || s.size == BATCH || m.size == BATCH
        val (newS, newM) = (if (more) maxOf(topS, sms) else maxS) to (if (more) maxOf(topM, mms) else maxM)
        return result(f.rows, newS, newM, more && (newS > sms || newM > mms), false)
    }

    private class Fit(val rows: List<Row>, val cut: Boolean)
    /** Keeps a message list below the frame limit, dropping the ones with the highest ids last. */
    private fun fit(rows: List<Row>): Fit {
        var size = 0
        val kept = rows.takeWhile { size += it.json.toString().length * 3; size < 3_000_000 }
        return Fit(kept, kept.size < rows.size)
    }

    private fun result(rows: List<Row>, sms: Long, mms: Long, more: Boolean, reset: Boolean) = buildJsonObject {
        put("messages", JsonArray(rows.map { it.json })); put("sms", sms); put("mms", mms)
        put("more", more); put("reset", reset); put("epoch", epoch)
    }

    fun page(thread: Long, before: Long, limit: Int): JsonObject {
        val s = sms("thread_id=$thread AND date<$before", "date DESC LIMIT ${limit + 1}")
        // MMS dates have whole seconds; floor-compare so nothing at the boundary is skipped.
        val m = mms("thread_id=$thread AND date*1000<$before", "date DESC LIMIT ${limit + 1}")
        val all = (s + m).sortedByDescending { it.date }
        if (all.size <= limit) return page(all, true)
        // Never split messages that share a timestamp across pages.
        val edge = all[limit - 1].date
        val extra = (sms("thread_id=$thread AND date=$edge", "_id") + mms("thread_id=$thread AND date*1000=$edge", "_id")).filter { it.date < before }
        val rows = (all.take(limit) + extra).distinctBy { it.kind to it.id }
        return page(rows, false)
    }
    private fun page(rows: List<Row>, end: Boolean): JsonObject {
        val f = fit(rows)
        return buildJsonObject { put("messages", JsonArray(f.rows.map { it.json })); put("end", end && !f.cut) }
    }

    fun part(id: Long, chunk: (ByteArray, Boolean) -> Unit) {
        (c.contentResolver.openInputStream(Uri.parse("content://mms/part/$id")) ?: error("missing")).use { i ->
            var cur = i.readNBytesCompat()
            while (true) {
                val next = i.readNBytesCompat()
                chunk(cur, next.isEmpty())
                if (next.isEmpty()) return
                cur = next
            }
        }
    }
    private fun java.io.InputStream.readNBytesCompat(): ByteArray {
        val b = ByteArray(256 * 1024)
        var n = 0
        while (n < b.size) { val k = read(b, n, b.size - n); if (k < 0) break; n += k }
        return b.copyOf(n)
    }

    fun threads(): JsonArray {
        val canon = query(Uri.parse("content://mms-sms/canonical-addresses"), arrayOf("_id", "address")) {
            it.getLong(0) to (it.getString(1) ?: "")
        }.toMap()
        val unread = HashMap<Long, Int>()
        query(SMS, arrayOf("thread_id"), "type=1 AND read=0") { unread.merge(it.getLong(0), 1, Int::plus) }
        query(MMS, arrayOf("thread_id"), "msg_box=1 AND read=0 AND m_type=132") { unread.merge(it.getLong(0), 1, Int::plus) }
        val uri = Uri.parse("content://mms-sms/conversations?simple=true")
        return JsonArray(query(uri, arrayOf("_id", "date", "recipient_ids", "snippet", "message_count"), "message_count>0", "date DESC") {
            val id = it.getLong(0)
            val date = it.getLong(1)
            var addrs = (it.getString(2) ?: "").split(' ').mapNotNull { r -> r.toLongOrNull()?.let(canon::get) }
            val synthetic = addrs.size == 1 && isSynthetic(addrs[0])
            val members = if (synthetic) members(id, date) else addrs
            if (synthetic) addrs = emptyList()
            buildJsonObject {
                put("id", id); put("date", date)
                put("title", members.joinToString(", ") { a -> nameOf(a) ?: a }.ifEmpty { "Group chat" })
                put("addresses", JsonArray(addrs.map(::JsonPrimitive)))
                put("group", synthetic || addrs.size > 1)
                put("snippet", (it.getString(3) ?: "").take(120))
                put("unread", unread[id] ?: 0)
                put("sms", addrs.isNotEmpty() && addrs.all(::isPhone))
                // RCS chats stored without numbers: who has written lately. Not necessarily everyone in it.
                if (synthetic) put("members", JsonArray(members.filter(::isPhone).map(::JsonPrimitive)))
            }
        })
    }

    /** The people who wrote recently in a group RCS thread; cached until it changes. */
    private fun members(thread: Long, date: Long): List<String> {
        groupMembers[thread]?.let { if (it.first == date) return it.second }
        val ids = query(MMS, arrayOf("_id"), "thread_id=$thread AND msg_box=1", "date DESC LIMIT 12") { it.getLong(0) }
        val m = ids.map(::sender).filter { it.isNotEmpty() }.distinct()
        groupMembers[thread] = date to m
        return m
    }

    /** Unread incoming messages of a chat newer than [since], for chats Tether Link has opened before. */
    fun unreadSince(thread: Long, since: Long): Int =
        query(SMS, arrayOf("_id"), "thread_id=$thread AND type=1 AND read=0 AND date>$since") { 1 }.size +
            query(MMS, arrayOf("_id"), "thread_id=$thread AND msg_box=1 AND read=0 AND m_type=132 AND date>${since / 1000}") { 1 }.size

    /** Real recipients of one conversation; empty for group RCS, which SMS cannot reach. */
    fun addresses(thread: Long): List<String> {
        val ids = query(Uri.parse("content://mms-sms/conversations?simple=true"), arrayOf("recipient_ids"), "_id=$thread") { it.getString(0) ?: "" }
            .firstOrNull()?.split(' ')?.mapNotNull { it.toLongOrNull() } ?: return emptyList()
        val canon = query(Uri.parse("content://mms-sms/canonical-addresses"), arrayOf("_id", "address")) { it.getLong(0) to (it.getString(1) ?: "") }.toMap()
        // All or nothing: a partly resolved group must not be sent to.
        val a = ids.map { canon[it] ?: return emptyList() }
        return if (a.all(::isPhone)) a else emptyList()
    }

    /** The newest incoming messages, for matching notifications to conversations. */
    fun recentIncoming(): List<Routes.Incoming> {
        val since = System.currentTimeMillis() - 2 * Routes.WINDOW_MS
        return (sms("date>$since AND type=1", "date DESC LIMIT 60") + mms("date>${since / 1000} AND msg_box=1", "date DESC LIMIT 60"))
            .filter { !it.out }.map { Routes.Incoming(it.thread, it.body, it.date, it.sender) }
    }

    /** Contact name for a number. All contacts are read once: one lookup per number took seconds. */
    fun nameOf(address: String): String? {
        if (!isPhone(address)) return null
        val book = contacts ?: synchronized(this) { contacts ?: readContacts().also { contacts = it } }
        return book[key(address)]?.ifEmpty { null }
    }
    fun recentCalls(): JsonArray {
        val u = CallLog.Calls.CONTENT_URI.buildUpon().appendQueryParameter(CallLog.Calls.LIMIT_PARAM_KEY, "100").build()
        val cols = arrayOf(CallLog.Calls._ID, CallLog.Calls.NUMBER, CallLog.Calls.CACHED_NAME, CallLog.Calls.DATE,
            CallLog.Calls.DURATION, CallLog.Calls.TYPE, CallLog.Calls.NUMBER_PRESENTATION)
        return buildJsonArray {
            c.contentResolver.query(u, cols, null, null, "${CallLog.Calls.DATE} DESC")?.use { q ->
                var n = 0
                while (q.moveToNext() && n++ < 100) addJsonObject {
                    val num = if (q.getInt(6) == CallLog.Calls.PRESENTATION_ALLOWED) q.getString(1).orEmpty() else ""
                    put("id", q.getLong(0)); put("number", num)
                    put("name", (nameOf(num) ?: q.getString(2).orEmpty()).take(100))
                    put("date", q.getLong(3)); put("duration", q.getLong(4))
                    put("type", when (q.getInt(5)) {
                        CallLog.Calls.INCOMING_TYPE, CallLog.Calls.ANSWERED_EXTERNALLY_TYPE -> "incoming"
                        CallLog.Calls.OUTGOING_TYPE -> "outgoing"
                        CallLog.Calls.MISSED_TYPE -> "missed"
                        CallLog.Calls.REJECTED_TYPE -> "declined"
                        CallLog.Calls.BLOCKED_TYPE -> "blocked"
                        CallLog.Calls.VOICEMAIL_TYPE -> "voicemail"
                        else -> "other"
                    })
                }
            }
        }
    }

    /** Every contact with a phone number, by name. */
    fun contactList(): JsonArray {
        val k = ContactsContract.CommonDataKinds.Phone.CONTENT_URI
        val cols = arrayOf(ContactsContract.CommonDataKinds.Phone.DISPLAY_NAME, ContactsContract.CommonDataKinds.Phone.NUMBER,
            ContactsContract.CommonDataKinds.Phone.TYPE, ContactsContract.CommonDataKinds.Phone.LABEL)
        val seen = HashSet<Pair<String, String>>()
        return buildJsonArray {
            c.contentResolver.query(k, cols, null, null, "${ContactsContract.CommonDataKinds.Phone.DISPLAY_NAME} COLLATE LOCALIZED")?.use { q ->
                while (q.moveToNext() && seen.size < 5000) {
                    val name = q.getString(0).orEmpty().take(100)
                    val num = q.getString(1).orEmpty().take(40)
                    // The same number is often stored once per account.
                    if (num.isEmpty() || !seen.add(name to key(num))) continue
                    addJsonObject {
                        put("name", name); put("number", num)
                        put("label", ContactsContract.CommonDataKinds.Phone.getTypeLabel(c.resources, q.getInt(2), q.getString(3)).toString().take(40))
                    }
                }
            }
        }
    }

    fun forgetNames() { contacts = null }

    @Volatile private var contacts: Map<String, String>? = null
    private val country by lazy {
        (c.getSystemService(android.telephony.TelephonyManager::class.java)?.simCountryIso?.ifEmpty { null } ?: java.util.Locale.getDefault().country).uppercase()
    }
    private val keys = ConcurrentHashMap<String, String>()
    private fun key(a: String) = keys.getOrPut(a) { PhoneNumberUtils.formatNumberToE164(a, country) ?: a.filter { it.isDigit() } }

    private fun readContacts(): Map<String, String> {
        val out = HashMap<String, String>()
        val p = ContactsContract.CommonDataKinds.Phone.CONTENT_URI
        try {
            query(p, arrayOf(ContactsContract.CommonDataKinds.Phone.NUMBER, ContactsContract.CommonDataKinds.Phone.NORMALIZED_NUMBER, ContactsContract.CommonDataKinds.Phone.DISPLAY_NAME)) {
                val n = it.getString(2) ?: return@query
                val k = it.getString(1) ?: it.getString(0)?.let(::key) ?: return@query
                // Two contacts sharing a number: show the number, since names also decide routing.
                out.merge(k, n) { x, y -> if (x == y) x else "" }
            }
        } catch (e: SecurityException) { return emptyMap() }
        return out
    }

    companion object {
        val SMS: Uri = Telephony.Sms.CONTENT_URI
        val MMS: Uri = Telephony.Mms.CONTENT_URI
        val PART: Uri = Uri.parse("content://mms/part")
        private const val BACK = 5
        private const val BATCH = 200
        fun isPhone(a: String) = a.any { it.isDigit() } && a.all { it.isDigit() || it in "+-() ." }
        private fun isSynthetic(a: String) = !isPhone(a) && '@' in a && a.length > 30
    }
}
