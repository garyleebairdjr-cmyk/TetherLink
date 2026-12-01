package link.tether.app

import android.accounts.AccountManager
import android.Manifest
import android.content.ContentProviderOperation
import android.content.ContentResolver
import android.content.ContentUris
import android.content.Context
import android.content.OperationApplicationException
import android.content.pm.PackageManager
import android.database.Cursor
import android.net.Uri
import android.provider.ContactsContract
import android.provider.ContactsContract.CommonDataKinds.Email
import android.provider.ContactsContract.CommonDataKinds.Organization
import android.provider.ContactsContract.CommonDataKinds.Phone
import android.provider.ContactsContract.CommonDataKinds.Photo
import android.provider.ContactsContract.CommonDataKinds.StructuredName
import android.provider.ContactsContract.Contacts
import android.provider.ContactsContract.Data
import android.provider.ContactsContract.RawContacts
import kotlinx.serialization.json.*
import link.tether.protocol.*

/**
 * The phone's contacts. One contact can be made of several "raw" contacts from different
 * accounts; some (WhatsApp, for example) are read-only and are never changed here.
 */
class ContactBook(private val c: Context) {
    private val cr: ContentResolver = c.contentResolver
    private class Raw(val id: Long, val contact: Long, val type: String?, val name: String?, val version: Int, val writable: Boolean)

    private fun <T> rows(u: Uri, cols: Array<String>, where: String? = null, args: Array<String>? = null, order: String? = null, f: (Cursor) -> T): List<T> =
        cr.query(u, cols, where, args, order)?.use { q -> buildList { while (q.moveToNext()) add(f(q)) } }.orEmpty()

    private fun raws(contact: Long? = null): List<Raw> {
        val uploads = ContentResolver.getSyncAdapterTypes().filter { it.authority == ContactsContract.AUTHORITY && it.supportsUploading() }.map { it.accountType }.toSet()
        return rows(RawContacts.CONTENT_URI, arrayOf(RawContacts._ID, RawContacts.CONTACT_ID, RawContacts.ACCOUNT_TYPE, RawContacts.ACCOUNT_NAME, RawContacts.VERSION, RawContacts.RAW_CONTACT_IS_READ_ONLY),
            "${RawContacts.DELETED}=0" + if (contact != null) " AND ${RawContacts.CONTACT_ID}=$contact" else "", null, RawContacts._ID) {
            val type = it.getString(2)
            Raw(it.getLong(0), it.getLong(1), type, it.getString(3), it.getInt(4), it.getInt(5) == 0 && (type == null || type == SAMSUNG_LOCAL || type in uploads))
        }
    }
    private fun rev(l: List<Raw>) = l.sortedBy { it.id }.joinToString(",") { "${it.id}:${it.version}" }

    /** Accounts new contacts can be saved to, the most used first. */
    private fun accounts(l: List<Raw>) = l.filter { it.writable }.groupingBy { it.type to it.name }.eachCount().entries.sortedByDescending { it.value }.map { it.key }

    private class Row(val id: Long, val raw: Long, val contact: Long, val mime: String, val d: List<String?>)
    private fun data(where: String) = rows(Data.CONTENT_URI, arrayOf(Data._ID, Data.RAW_CONTACT_ID, Data.CONTACT_ID, Data.MIMETYPE, Data.DATA1, Data.DATA2, Data.DATA3),
        "${Data.MIMETYPE} IN ('${Phone.CONTENT_ITEM_TYPE}','${Email.CONTENT_ITEM_TYPE}','${StructuredName.CONTENT_ITEM_TYPE}','${Organization.CONTENT_ITEM_TYPE}') AND $where", null, Data._ID) {
        Row(it.getLong(0), it.getLong(1), it.getLong(2), it.getString(3), listOf(it.getString(4), it.getString(5), it.getString(6)))
    }
    private fun value(r: Row): ContactValue {
        val t = r.d[1]?.toIntOrNull() ?: 0
        val known = (if (r.mime == Phone.CONTENT_ITEM_TYPE) PHONE else EMAIL).entries.find { it.value == t }?.key
        val label = if (known != null) "" else
            if (r.mime == Phone.CONTENT_ITEM_TYPE) Phone.getTypeLabel(c.resources, t, r.d[2]).toString() else Email.getTypeLabel(c.resources, t, r.d[2]).toString()
        return ContactValue(emptyList(), r.d[0].orEmpty().trim(), known ?: "custom", label)
    }

    fun list(): JsonObject {
        val raws = raws()
        val byContact = raws.groupBy { it.contact }
        val data = data("1=1").groupBy { it.contact }
        val contacts = buildJsonArray {
            rows(Contacts.CONTENT_URI, arrayOf(Contacts._ID, Contacts.DISPLAY_NAME_PRIMARY, Contacts.STARRED, Contacts.PHOTO_ID, Contacts.PHOTO_FILE_ID, Contacts.IN_VISIBLE_GROUP, Contacts.HAS_PHONE_NUMBER),
                null, null, "${Contacts.DISPLAY_NAME_PRIMARY} COLLATE LOCALIZED") {
                if (it.getInt(5) == 0 && it.getInt(6) == 0) null
                else one(it.getLong(0), it.getString(1).orEmpty(), it.getInt(2) != 0, if (it.isNull(3)) "" else "${it.getLong(3)}-${it.getLong(4)}", byContact[it.getLong(0)].orEmpty(), data[it.getLong(0)].orEmpty())
            }.filterNotNull().take(5000).forEach(::add)
        }
        return buildJsonObject {
            put("contacts", contacts)
            putJsonArray("accounts") { accounts(raws).take(10).forEach { (t, n) -> addJsonObject { put("type", t ?: ""); put("name", n ?: ""); put("label", label(t)) } } }
            put("canEdit", canEdit())
        }
    }
    private fun label(type: String?) = when (type) {
        null, SAMSUNG_LOCAL -> "This phone only"
        "com.google" -> "Google"
        else -> AccountManager.get(c).authenticatorTypes.find { it.type == type }?.let { a ->
            try { c.packageManager.getResourcesForApplication(a.packageName).getString(a.labelId) } catch (_: Exception) { null }
        } ?: type
    }
    private fun one(id: Long, name: String, starred: Boolean, photo: String, raws: List<Raw>, data: List<Row>): JsonObject {
        val writable = raws.filter { it.writable }.map { it.id }.toSet()
        // Show the name from the part that would be edited.
        val n = data.filter { it.mime == StructuredName.CONTENT_ITEM_TYPE }.let { l -> l.find { it.raw in writable } ?: l.firstOrNull() }
        val org = data.filter { it.mime == Organization.CONTENT_ITEM_TYPE }.let { l -> l.find { it.raw in writable } ?: l.firstOrNull() }
        fun values(mime: String) = buildJsonArray {
            // The same value is often stored once per account; one entry stands for all of them.
            data.filter { it.mime == mime && !it.d[0].isNullOrBlank() }.groupBy { value(it).value.filterNot { ch -> ch in " -()." } }.values.forEach { g ->
                val own = g.filter { it.raw in writable }
                val v = value(own.firstOrNull() ?: g[0])
                addJsonObject {
                    put("value", v.value); put("type", v.type); put("label", v.label); put("ro", own.isEmpty())
                    putJsonArray("ids") { own.forEach { add(it.id) } }
                }
            }
        }
        return buildJsonObject {
            put("id", id); put("rev", rev(raws)); put("name", name.take(200)); put("starred", starred); put("photo", photo)
            put("first", n?.d?.get(1).orEmpty()); put("last", n?.d?.get(2).orEmpty()); put("company", org?.d?.get(0).orEmpty())
            put("editable", writable.isNotEmpty()); put("account", raws.firstOrNull { it.writable }?.let { label(it.type) } ?: raws.firstOrNull()?.let { label(it.type) } ?: "")
            put("phones", values(Phone.CONTENT_ITEM_TYPE)); put("emails", values(Email.CONTENT_ITEM_TYPE))
        }
    }

    private fun canEdit() = c.checkSelfPermission(Manifest.permission.WRITE_CONTACTS) == PackageManager.PERMISSION_GRANTED
    private fun need() { if (!canEdit()) throw ContactException("Allow Edit contacts in Tether Link on the phone first.") }
    private fun mine(contact: Long, rev: String): List<Raw> {
        val all = raws(contact)
        if (all.isEmpty()) throw ContactException("This contact is no longer on the phone.")
        if (rev(all) != rev) throw ContactException("This contact changed on the phone. Reload it and try again.")
        return all
    }

    /** Returns the contact's id. */
    fun save(e: ContactEdit): Long {
        need()
        val ops = ArrayList<ContentProviderOperation>()
        fun fields(b: ContentProviderOperation.Builder, mime: String, v: ContactValue) {
            val t = (if (mime == Phone.CONTENT_ITEM_TYPE) PHONE else EMAIL)[v.type] ?: 0
            b.withValue(Data.DATA1, v.value).withValue(Data.DATA2, t).withValue(Data.DATA3, if (t == 0) v.label.ifEmpty { "Other" } else null)
        }
        fun insert(raw: Long?, mime: String, f: ContentProviderOperation.Builder.() -> Unit) {
            val b = ContentProviderOperation.newInsert(Data.CONTENT_URI).withValue(Data.MIMETYPE, mime)
            if (raw == null) b.withValueBackReference(Data.RAW_CONTACT_ID, 0) else b.withValue(Data.RAW_CONTACT_ID, raw)
            ops += b.apply(f).build()
        }
        fun at(id: Long) = ContentUris.withAppendedId(Data.CONTENT_URI, id)
        if (e.id == 0L) {
            val choices = accounts(raws())
            val acc = choices.find { it.first == e.accountType && it.second == e.accountName } ?: choices.firstOrNull() ?: (null to null)
            ops += ContentProviderOperation.newInsert(RawContacts.CONTENT_URI).withValue(RawContacts.ACCOUNT_TYPE, acc.first).withValue(RawContacts.ACCOUNT_NAME, acc.second)
                .withValue(RawContacts.STARRED, if (e.starred) 1 else 0).build()
            if (e.first.isNotEmpty() || e.last.isNotEmpty()) insert(null, StructuredName.CONTENT_ITEM_TYPE) { withValue(StructuredName.GIVEN_NAME, e.first).withValue(StructuredName.FAMILY_NAME, e.last) }
            if (e.company.isNotEmpty()) insert(null, Organization.CONTENT_ITEM_TYPE) { withValue(Organization.COMPANY, e.company).withValue(Organization.TYPE, Organization.TYPE_WORK) }
            e.phones.forEach { v -> insert(null, Phone.CONTENT_ITEM_TYPE) { fields(this, Phone.CONTENT_ITEM_TYPE, v) } }
            e.emails.forEach { v -> insert(null, Email.CONTENT_ITEM_TYPE) { fields(this, Email.CONTENT_ITEM_TYPE, v) } }
        } else {
            val all = mine(e.id, e.rev)
            val own = all.filter { it.writable }
            if (own.isEmpty()) throw ContactException("This contact comes from an app that does not allow changes.")
            val ids = own.map { it.id }
            val data = data("${Data.RAW_CONTACT_ID} IN (${ids.joinToString(",")})")
            // The whole change is refused if anything moved since the computer read it.
            own.forEach { r ->
                ops += ContentProviderOperation.newAssertQuery(ContentUris.withAppendedId(RawContacts.CONTENT_URI, r.id)).withValue(RawContacts.VERSION, r.version).withExpectedCount(1).build()
            }
            val names = data.filter { it.mime == StructuredName.CONTENT_ITEM_TYPE }
            val shown = names.firstOrNull()
            if ((shown?.d?.get(1).orEmpty() to shown?.d?.get(2).orEmpty()) != (e.first to e.last)) {
                if (names.isEmpty()) insert(ids[0], StructuredName.CONTENT_ITEM_TYPE) { withValue(StructuredName.GIVEN_NAME, e.first).withValue(StructuredName.FAMILY_NAME, e.last) }
                // Only these two parts are set, so titles, middle names and suffixes stay.
                names.forEach { ops += ContentProviderOperation.newUpdate(at(it.id)).withValue(StructuredName.GIVEN_NAME, e.first).withValue(StructuredName.FAMILY_NAME, e.last).build() }
            }
            val org = data.firstOrNull { it.mime == Organization.CONTENT_ITEM_TYPE }
            if (org?.d?.get(0).orEmpty() != e.company) {
                if (org == null) insert(ids[0], Organization.CONTENT_ITEM_TYPE) { withValue(Organization.COMPANY, e.company).withValue(Organization.TYPE, Organization.TYPE_WORK) }
                else ops += ContentProviderOperation.newUpdate(at(org.id)).withValue(Organization.COMPANY, e.company.ifEmpty { null }).build()
            }
            for ((mime, wanted) in listOf(Phone.CONTENT_ITEM_TYPE to e.phones, Email.CONTENT_ITEM_TYPE to e.emails)) {
                // A blank row is not shown on the computer, so it must not count as removed there.
                val owned = data.filter { it.mime == mime && !it.d[0].isNullOrBlank() }.associate { it.id to value(it) }
                val p = ContactEdit.plan(owned, wanted)
                p.delete.forEach { ops += ContentProviderOperation.newDelete(at(it)).build() }
                p.update.forEach { (id, v) -> ops += ContentProviderOperation.newUpdate(at(id)).also { fields(it, mime, v) }.build() }
                p.insert.forEach { v -> insert(ids[0], mime) { fields(this, mime, v) } }
            }
            val star = rows(ContentUris.withAppendedId(Contacts.CONTENT_URI, e.id), arrayOf(Contacts.STARRED)) { it.getInt(0) != 0 }.firstOrNull()
            if (star != e.starred) ops += ContentProviderOperation.newUpdate(ContentUris.withAppendedId(Contacts.CONTENT_URI, e.id)).withValue(Contacts.STARRED, if (e.starred) 1 else 0).build()
        }
        val res = try { cr.applyBatch(ContactsContract.AUTHORITY, ops) }
            catch (x: OperationApplicationException) { throw ContactException("This contact changed on the phone. Reload it and try again.") }
            catch (x: IllegalArgumentException) { throw ContactException("The phone does not allow saving to that account.") }
        if (e.id != 0L) return e.id
        val raw = res.firstOrNull()?.uri?.let(ContentUris::parseId) ?: throw ContactException("The phone did not save the contact.")
        return raws().find { it.id == raw }?.contact ?: 0L
    }

    fun delete(id: Long, rev: String) {
        need()
        mine(id, rev)
        if (cr.delete(ContentUris.withAppendedId(Contacts.CONTENT_URI, id), null, null) == 0) throw ContactException("The phone did not delete the contact.")
    }

    /** A small picture, or null. */
    fun photo(id: Long): ByteArray? =
        Contacts.openContactPhotoInputStream(cr, ContentUris.withAppendedId(Contacts.CONTENT_URI, id), false)?.use { it.readBytes() }?.takeIf { it.size <= ContactPhoto.MAX }

    fun setPhoto(id: Long, rev: String, jpeg: ByteArray?) {
        need()
        val own = mine(id, rev).filter { it.writable }
        if (own.isEmpty()) throw ContactException("This contact comes from an app that does not allow changes.")
        if (jpeg == null) {
            cr.delete(Data.CONTENT_URI, "${Data.MIMETYPE}='${Photo.CONTENT_ITEM_TYPE}' AND ${Data.RAW_CONTACT_ID} IN (${own.joinToString(",") { it.id.toString() }})", null)
            return
        }
        val raw = ContentUris.withAppendedId(RawContacts.CONTENT_URI, own[0].id)
        val fd = cr.openAssetFileDescriptor(Uri.withAppendedPath(raw, RawContacts.DisplayPhoto.CONTENT_DIRECTORY), "rw") ?: throw ContactException("The phone did not save the picture.")
        fd.createOutputStream().use { it.write(jpeg) }
        fd.close()
        // The phone processes the picture after the file is closed; then make it the one shown.
        repeat(30) {
            val row = rows(Data.CONTENT_URI, arrayOf(Data._ID), "${Data.MIMETYPE}='${Photo.CONTENT_ITEM_TYPE}' AND ${Data.RAW_CONTACT_ID}=${own[0].id}") { it.getLong(0) }.firstOrNull()
            if (row != null) {
                cr.applyBatch(ContactsContract.AUTHORITY, arrayListOf(ContentProviderOperation.newUpdate(ContentUris.withAppendedId(Data.CONTENT_URI, row)).withValue(Data.IS_SUPER_PRIMARY, 1).build()))
                return
            }
            Thread.sleep(100)
        }
        throw ContactException("The phone did not save the picture.")
    }

    companion object {
        private const val SAMSUNG_LOCAL = "vnd.sec.contact.phone"
        private val PHONE = mapOf("mobile" to Phone.TYPE_MOBILE, "home" to Phone.TYPE_HOME, "work" to Phone.TYPE_WORK, "main" to Phone.TYPE_MAIN, "other" to Phone.TYPE_OTHER)
        private val EMAIL = mapOf("home" to Email.TYPE_HOME, "work" to Email.TYPE_WORK, "other" to Email.TYPE_OTHER)
    }
}
