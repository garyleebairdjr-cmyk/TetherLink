package link.tether.app

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import kotlinx.serialization.json.*
import link.tether.protocol.Ui

data class ChatThread(val id: Long, val date: Long, val title: String, val addresses: List<String>, val group: Boolean,
                      val snippet: String, val unread: Int, val sms: Boolean, val members: List<String>) {
    /** The one number of a one-to-one chat, when it can be dialled. */
    val solo get() = if (!group && addresses.size == 1) Ui.dialable(addresses[0])?.let { addresses[0] } else null
}
data class ChatPart(val id: Long, val mime: String, val name: String) { val image get() = mime in IMAGES }
data class ChatMsg(val kind: String, val id: Long, val date: Long, val out: Boolean, val sender: String, val body: String,
                   val rcs: Boolean, val read: Boolean, val status: String, val parts: List<ChatPart>) { val key get() = "$kind:$id" }
/** A message this app is sending, or could not send. Kept in memory only. */
data class Pending(val cid: Long, val thread: Long, val text: String, val state: String, val error: String, val at: Long)

private val IMAGES = setOf("image/jpeg", "image/png", "image/gif", "image/webp")

/**
 * The phone's texts for the Chats tab, from the same code that feeds the computer ([Messages],
 * [Sender], [NotifService]), or from demo/fixture.json in demo mode. Read and hidden marks are
 * Tether Link's own (Android lets only the default texting app change messages), kept in this
 * app's preferences, as the computer keeps them in its cache.
 */
object ChatData {
    fun threads(c: Context): List<ChatThread> {
        val all = if (Demo.on) DemoChats.threads() else LinkService.messages(c).threads().map { thread(it.jsonObject) }
        val marks = Marks(c)
        return all.filter { !marks.hidden(it.id, it.date) }.map { t ->
            val seen = marks.seen(t.id)
            val unread = when {
                marks.forcedUnread(t.id) -> maxOf(1, t.unread)
                seen >= t.date || t.unread == 0 -> 0
                // Opened here before: only what arrived since counts (the phone's own read flag may never change).
                seen > 0 && !Demo.on -> runCatching { LinkService.messages(c).unreadSince(t.id, seen) }.getOrDefault(t.unread)
                else -> t.unread
            }
            t.copy(unread = unread)
        }
    }

    /** The newest [limit] messages of a chat, oldest first, and whether that is all of them. */
    fun messages(c: Context, thread: Long, limit: Int): Pair<List<ChatMsg>, Boolean> {
        val marks = Marks(c)
        val (rows, end) = if (Demo.on) DemoChats.messages(thread) to true else {
            val p = LinkService.messages(c).page(thread, System.currentTimeMillis() + 60_000, limit)
            p["messages"]!!.jsonArray.map { msg(it.jsonObject) } to (p["end"]?.jsonPrimitive?.boolean ?: true)
        }
        val since = marks.hiddenBefore(thread)
        return rows.filter { it.date > since && !marks.messageHidden(it.key) }.sortedBy { it.date } to end
    }

    /** Sends as the user chose: "sms" (SMS, or group MMS) or "reply" (Google Messages' notification). Blocks. */
    fun send(c: Context, thread: Long, addresses: List<String>, text: String, mode: String): Pair<String, String> {
        if (Demo.on) return "sent" to ""
        return sendText(c, Sender(c), thread, addresses, text, mode)
    }

    /** Whether the chat has a Google Messages notification to reply through, and whether it is still shown. */
    fun route(thread: Long): Pair<Boolean, Boolean> =
        if (Demo.on) DemoChats.route(thread) to true
        else NotifService.routes[thread]?.let { true to it.live } ?: (false to false)

    fun markRead(c: Context, ids: Collection<Long>, threads: List<ChatThread>) {
        val m = Marks(c)
        ids.forEach { id -> m.read(id, upTo(threads, id)) }
        // Google Messages honours its notification's Mark as read; the phone's own unread state follows.
        if (!Demo.on) ids.forEach { id -> NotifService.routes[id]?.let { r -> NotifService.instance?.markRead(r.key) } }
    }
    fun markUnread(c: Context, id: Long) = Marks(c).unread(id)
    fun hide(c: Context, ids: Collection<Long>, threads: List<ChatThread>) {
        val m = Marks(c)
        ids.forEach { id -> m.hide(id, upTo(threads, id)) }
    }
    fun hideMessage(c: Context, key: String) = Marks(c).hideMessage(key)
    /** The end of the chat's newest second: Android's chat list keeps whole seconds, its messages milliseconds. */
    private fun upTo(threads: List<ChatThread>, id: Long) = (threads.firstOrNull { it.id == id }?.date ?: System.currentTimeMillis()) / 1000 * 1000 + 999

    /** A picture from a message, scaled down to about [px] on its longer side. */
    fun picture(c: Context, part: ChatPart, px: Int): Bitmap? {
        if (Demo.on) return DemoChats.picture(px)
        val uri = Uri.parse("content://mms/part/${part.id}")
        return runCatching {
            val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            c.contentResolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, o) }
            var s = 1
            while (maxOf(o.outWidth, o.outHeight) / (s * 2) >= px) s *= 2
            c.contentResolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, BitmapFactory.Options().apply { inSampleSize = s }) }
        }.getOrNull()
    }

    /** Saves a message's file to Downloads; the name it was saved as, or null. */
    fun save(c: Context, part: ChatPart): String? {
        if (Demo.on) return part.name
        return runCatching {
            val v = android.content.ContentValues().apply {
                put(android.provider.MediaStore.Downloads.DISPLAY_NAME, part.name.replace('/', '_'))
                put(android.provider.MediaStore.Downloads.MIME_TYPE, part.mime)
            }
            val to = c.contentResolver.insert(android.provider.MediaStore.Downloads.EXTERNAL_CONTENT_URI, v) ?: return null
            c.contentResolver.openOutputStream(to)?.use { out ->
                c.contentResolver.openInputStream(Uri.parse("content://mms/part/${part.id}"))?.use { it.copyTo(out) }
            }
            part.name
        }.getOrNull()
    }

    /** Everyone in the address book with a number, for choosing recipients. */
    fun people(c: Context): List<Ui.Person> =
        if (Demo.on) DemoChats.people() else runCatching {
            LinkService.messages(c).contactList().map { val o = it.jsonObject; Ui.Person(o.s("name"), o.s("number"), o.s("label")) }
        }.getOrDefault(emptyList())

    fun nameOf(c: Context, number: String): String? =
        if (Demo.on) DemoChats.people().firstOrNull { Ui.numberKey(it.number) == Ui.numberKey(number) }?.name
        else runCatching { LinkService.messages(c).nameOf(number) }.getOrNull()

    /** A chat named only by a number shows it formatted, as the computer does. */
    fun thread(o: JsonObject) = ChatThread(o.l("id"), o.l("date"), o.s("title").let { t -> if (Ui.dialable(t) != null) Ui.formatPhone(t) else t }, o.list("addresses"), o.b("group"), o.s("snippet"),
        o.l("unread").toInt(), o.b("sms"), o.list("members"))
    fun msg(o: JsonObject) = ChatMsg(o.s("kind"), o.l("id"), o.l("date"), o.b("out"), o.s("sender"), o.s("body"), o.b("rcs"), o.b("read"), o.s("status"),
        o["parts"]?.jsonArray?.map { p -> p.jsonObject.let { ChatPart(it.l("id"), it.s("mime"), it.s("name")) } } ?: emptyList())

    private fun JsonObject.s(k: String) = this[k]?.jsonPrimitive?.contentOrNull ?: ""
    private fun JsonObject.l(k: String) = this[k]?.jsonPrimitive?.longOrNull ?: 0L
    private fun JsonObject.b(k: String) = this[k]?.jsonPrimitive?.booleanOrNull ?: false
    private fun JsonObject.list(k: String) = this[k]?.jsonArray?.map { it.jsonPrimitive.content } ?: emptyList()

    /** Tether Link's own read and hidden marks. */
    private class Marks(c: Context) {
        private val p = c.getSharedPreferences(if (Demo.on) "chats-demo" else "chats", Context.MODE_PRIVATE)
        fun seen(id: Long) = p.getLong("seen.$id", 0)
        fun forcedUnread(id: Long) = p.getBoolean("unread.$id", false)
        fun read(id: Long, date: Long) = p.edit().putLong("seen.$id", maxOf(date, seen(id))).remove("unread.$id").apply()
        fun unread(id: Long) = p.edit().putBoolean("unread.$id", true).remove("seen.$id").apply()
        fun hiddenBefore(id: Long) = p.getLong("hidden.$id", 0)
        /** A chat hidden from Tether Link comes back with its next message, showing only what came after. */
        fun hidden(id: Long, date: Long) = hiddenBefore(id) >= date
        fun hide(id: Long, date: Long) = p.edit().putLong("hidden.$id", date).putLong("seen.$id", date).remove("unread.$id").apply()
        fun messageHidden(key: String) = p.getStringSet("gone", emptySet())!!.contains(key)
        fun hideMessage(key: String) = p.edit().putStringSet("gone", p.getStringSet("gone", emptySet())!! + key).apply()
    }
}

/**
 * The one way texts are sent, for the computer ([Backend.send]) and for this phone's Chats tab:
 * "reply" goes through the chat's Google Messages notification and never falls back to SMS by
 * itself; "sms" sends SMS, or group MMS to several. A chat's own recipients win over [addresses].
 */
fun sendText(c: Context, sender: Sender, thread: Long, addresses: List<String>, text: String, mode: String): Pair<String, String> {
    if (text.isBlank() || text.length > 5000) return "failed" to "Message is empty or too long"
    if (mode == "reply") {
        val r = NotifService.routes[thread] ?: return "failed" to "No Google Messages reply is available for this chat"
        return NotifService.reply(c, r.action, text)
    }
    val to = if (thread > 0) LinkService.messages(c).addresses(thread) else addresses
    return sender.send(to, text)
}
