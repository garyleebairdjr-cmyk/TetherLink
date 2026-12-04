package link.tether.app

import android.content.ContentUris
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.provider.ContactsContract
import kotlinx.serialization.json.*
import link.tether.protocol.ContactEdit
import link.tether.protocol.ContactValue
import link.tether.protocol.Ui
import java.io.ByteArrayOutputStream

/** One phone number or e-mail of a contact. [ro] values come from an app that does not allow changes. */
data class CVal(val value: String, val type: String, val label: String = "", val ro: Boolean = false, val ids: List<Long> = emptyList())

/** Where a contact is saved: "This phone only", "Google", or another app. */
data class Place(val label: String, val type: String, val name: String)

data class Contact(
    val id: Long, val rev: String, val name: String, val first: String, val last: String, val company: String,
    val starred: Boolean, val photo: Boolean, val editable: Boolean, val account: String, val where: List<Place>,
    val phones: List<CVal>, val emails: List<CVal>,
) {
    val card get() = Ui.Card(id, name, company, phones.map { it.value }, emails.map { it.value }, editable)
    val shown get() = name.ifEmpty { phones.firstOrNull()?.value?.let(Ui::formatPhone) ?: "No name" }
    /** google, phone or other, as the desktop's placeOf(). */
    val places get() = where.map { if (it.type == "com.google") "google" else if (it.label == "This phone only") "phone" else "other" }
}

data class Book(val list: List<Contact>, val accounts: List<Place>, val canEdit: Boolean)

data class CallRow(val id: Long, val number: String, val name: String, val date: Long, val duration: Long, val type: String)

/** A contact being edited; [id] 0 is a new one. */
data class Draft(
    val id: Long = 0, val rev: String = "", val first: String = "", val last: String = "", val company: String = "",
    val starred: Boolean = false, val phones: List<CVal> = emptyList(), val emails: List<CVal> = emptyList(), val account: Int = 0,
)

/**
 * The phone's contacts and call log, read and changed with the code that serves the computer
 * (ContactBook, Messages.recentCalls). In demo mode: demo/fixture.json, changed only in memory.
 */
object PeopleData {
    private var demo: MutableList<Contact>? = null
    private var demoNext = 100L

    fun book(c: Context): Book {
        if (Demo.on) return Book(demoList().toList(), listOf(Place("This phone only", "", "")), true)
        val o = ContactBook(c).list()
        val accounts = o["accounts"]!!.jsonArray.map { val a = it.jsonObject; Place(a.s("label"), a.s("type"), a.s("name")) }
        return Book(o["contacts"]!!.jsonArray.map { contact(it.jsonObject) }, accounts, o["canEdit"]?.jsonPrimitive?.boolean == true)
    }

    private fun contact(o: JsonObject) = Contact(o.l("id"), o.s("rev"), o.s("name"), o.s("first"), o.s("last"), o.s("company"),
        o.b("starred"), o.s("photo").isNotEmpty(), o.b("editable"), o.s("account"),
        o["where"]?.jsonArray?.map { val w = it.jsonObject; Place(w.s("label"), w.s("type"), w.s("name")) }.orEmpty(),
        vals(o["phones"]), vals(o["emails"]))
    private fun vals(a: JsonElement?) = a?.jsonArray?.map { val v = it.jsonObject
        CVal(v.s("value"), v.s("type"), v.s("label"), v.b("ro"), v["ids"]?.jsonArray?.map { i -> i.jsonPrimitive.long }.orEmpty()) }.orEmpty()

    private fun demoList(): MutableList<Contact> = demo ?: Demo.fixture!!["contacts"]!!.jsonArray.map { e ->
        val o = e.jsonObject
        Contact(o.l("id"), "1", o.s("name"), o.s("first"), o.s("last"), o.s("company"), o.b("starred"), false, true, "This phone only",
            listOf(Place("This phone only", "", "")), vals(o["phones"]), vals(o["emails"]))
    }.let { l ->
        // The duplicates scene has one: the same number saved twice under another name.
        if (Demo.scene != "contacts-duplicates") l
        else l + Contact(9, "1", "Sam P.", "Sam", "P.", "", false, false, true, "This phone only", listOf(Place("This phone only", "", "")), listOf(CVal("(801) 555-0123", "work")), emptyList())
    }.sortedBy { it.name.lowercase() }.toMutableList().also { demo = it }

    fun forgetDemo() { demo = null }

    /** Saves a new or changed contact; returns its id. Throws ContactException with words for the user. */
    fun save(c: Context, d: Draft, accounts: List<Place>): Long {
        val phones = d.phones.filter { it.value.isNotBlank() }
        val emails = d.emails.filter { it.value.isNotBlank() }
        if (Demo.on) {
            val l = demoList()
            val id = if (d.id == 0L) demoNext++ else d.id
            val name = listOf(d.first, d.last).filter { it.isNotBlank() }.joinToString(" ").ifEmpty { d.company }
            val old = l.firstOrNull { it.id == id }
            l.removeAll { it.id == id }
            l += Contact(id, "1", name, d.first, d.last, d.company, d.starred, false, true, "This phone only", listOf(Place("This phone only", "", "")), phones, emails)
                .let { if (old != null) it.copy(photo = old.photo) else it }
            l.sortBy { it.name.lowercase() }
            return id
        }
        val acc = accounts.getOrNull(d.account)
        val e = ContactEdit(d.id, d.rev, d.first.trim(), d.last.trim(), d.company.trim(), d.starred,
            phones.map { ContactValue(it.ids, it.value.trim(), it.type, it.label) }, emails.map { ContactValue(it.ids, it.value.trim(), it.type, it.label) },
            acc?.type?.ifEmpty { null }, acc?.name?.ifEmpty { null })
        return ContactBook(c).save(e).also { changed(c) }
    }

    /** Favorite on or off; values from other apps are left alone, as on the computer. */
    fun star(c: Context, x: Contact): Long = save(c, draft(x).copy(starred = !x.starred), emptyList())

    fun delete(c: Context, x: Contact) {
        if (Demo.on) { demoList().removeAll { it.id == x.id }; return }
        ContactBook(c).delete(x.id, x.rev); changed(c)
    }

    fun merge(c: Context, group: List<Contact>): Long {
        if (Demo.on) {
            val l = demoList(); val first = group[0]
            l.removeAll { g -> group.any { it.id == g.id } }
            l += first.copy(phones = group.flatMap { it.phones }.distinctBy { Ui.numberKey(it.value) }, emails = group.flatMap { it.emails }.distinctBy { it.value.lowercase() })
            l.sortBy { it.name.lowercase() }
            return first.id
        }
        return ContactBook(c).merge(group.map { it.id }, group.map { it.rev }).also { changed(c) }
    }

    fun transfer(c: Context, x: Contact, to: Place, move: Boolean): Long =
        ContactBook(c).copy(x.id, x.rev, to.type.ifEmpty { null }, to.name.ifEmpty { null }, move).also { changed(c) }

    /** A picture from the gallery, made small enough for a contact (at most 720 pixels, JPEG). */
    fun setPhoto(c: Context, x: Contact, picked: android.net.Uri?) {
        if (Demo.on) { val l = demoList(); val i = l.indexOfFirst { it.id == x.id }; if (i >= 0) l[i] = l[i].copy(photo = picked != null); return }
        val jpeg = picked?.let { u ->
            val src = c.contentResolver.openInputStream(u)?.use { BitmapFactory.decodeStream(it) } ?: throw link.tether.protocol.ContactException("That picture could not be read.")
            val k = 720f / maxOf(src.width, src.height)
            val b = if (k < 1) Bitmap.createScaledBitmap(src, (src.width * k).toInt(), (src.height * k).toInt(), true) else src
            ByteArrayOutputStream().also { b.compress(Bitmap.CompressFormat.JPEG, 88, it) }.toByteArray()
        }
        ContactBook(c).setPhoto(x.id, x.rev, jpeg); changed(c)
    }

    /** The contact's large picture, or null. Demo contacts with a picture get the drawn landscape. */
    fun picture(c: Context, x: Contact): Bitmap? {
        if (Demo.on) return if (x.photo) DemoChats.picture(480) else null
        if (!x.photo) return null
        return runCatching {
            ContactsContract.Contacts.openContactPhotoInputStream(c.contentResolver, ContentUris.withAppendedId(ContactsContract.Contacts.CONTENT_URI, x.id), true)
                ?.use { BitmapFactory.decodeStream(it) }
        }.getOrNull()
    }

    fun draft(x: Contact) = Draft(x.id, x.rev, x.first, x.last, x.company, x.starred, x.phones.filter { !it.ro }, x.emails.filter { !it.ro })

    /** Names and pictures are cached by number elsewhere; a change makes them stale. */
    private fun changed(c: Context) { Photos.forget(); runCatching { LinkService.messages(c).forgetNames() } }

    fun calls(c: Context): List<CallRow> {
        if (Demo.on) {
            val now = System.currentTimeMillis()
            return Demo.fixture!!["calls"]!!.jsonArray.map { val o = it.jsonObject; CallRow(o.l("id"), o.s("number"), o.s("name"), now - o.l("ago") * 60_000, o.l("duration"), o.s("type")) }
        }
        return LinkService.messages(c).recentCalls().map { val o = it.jsonObject; CallRow(o.l("id"), o.s("number"), o.s("name"), o.l("date"), o.l("duration"), o.s("type")) }
    }

    private fun JsonObject.s(k: String) = this[k]?.jsonPrimitive?.contentOrNull ?: ""
    private fun JsonObject.l(k: String) = this[k]?.jsonPrimitive?.longOrNull ?: 0L
    private fun JsonObject.b(k: String) = this[k]?.jsonPrimitive?.booleanOrNull ?: false
}
