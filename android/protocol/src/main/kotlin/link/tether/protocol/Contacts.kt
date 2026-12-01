package link.tether.protocol

import kotlinx.serialization.json.*

/** A problem with a contact change, worded for the user. */
class ContactException(message: String) : Exception(message)

/** One phone number or e-mail. [ids] are the phone's own rows; empty means it is new. */
data class ContactValue(val ids: List<Long>, val value: String, val type: String, val label: String)

/** A checked contact change from the computer. [id] 0 means a new contact. */
data class ContactEdit(
    val id: Long, val rev: String, val first: String, val last: String, val company: String, val starred: Boolean,
    val phones: List<ContactValue>, val emails: List<ContactValue>, val accountType: String?, val accountName: String?,
) {
    companion object {
        val PHONE_TYPES = listOf("mobile", "home", "work", "main", "other", "custom")
        val EMAIL_TYPES = listOf("home", "work", "other", "custom")

        private fun clean(s: String, max: Int, what: String): String {
            val t = s.filterNot { it.isISOControl() }.trim()
            if (t.length > max) throw ContactException("$what is too long.")
            return t
        }
        private fun values(m: JsonObject, key: String, types: List<String>, check: (String) -> Boolean, what: String): List<ContactValue> {
            val a = m[key] as? JsonArray ?: throw ContactException("Nothing to save.")
            if (a.size > 30) throw ContactException("Too many entries.")
            return a.map { e ->
                val o = e as? JsonObject ?: throw ContactException("Nothing to save.")
                val v = clean(o.str("value"), 100, what)
                if (!check(v)) throw ContactException("\"${v.take(40)}\" is not a usable $what.")
                val t = o.str("type")
                if (t !in types) throw ContactException("Unknown type.")
                ContactValue((o["ids"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.longOrNull }, v, t, clean(o.str("label"), 60, "Label"))
            }
        }
        fun parse(m: JsonObject): ContactEdit {
            val phones = values(m, "phones", PHONE_TYPES, { v -> v.any { it in '0'..'9' } && v.all { it in '0'..'9' || it in "+-() .*#,;/x" } }, "phone number")
            val emails = values(m, "emails", EMAIL_TYPES, { v -> v.indexOf('@') in 1 until v.length - 1 && v.none { it.isWhitespace() } }, "e-mail address")
            val e = ContactEdit(
                m.long("id"), m.str("rev"), clean(m.str("first"), 100, "First name"), clean(m.str("last"), 100, "Last name"),
                clean(m.str("company"), 100, "Company"), m["starred"] == JsonPrimitive(true), phones, emails,
                m.str("accountType").ifEmpty { null }, m.str("accountName").ifEmpty { null },
            )
            if (e.id < 0) throw ContactException("Unknown contact.")
            if (e.first.isEmpty() && e.last.isEmpty() && e.company.isEmpty() && phones.isEmpty() && emails.isEmpty()) throw ContactException("Enter a name or a number.")
            return e
        }

        /** What to do with existing rows. Rows that are not [owned] are never touched. */
        fun plan(owned: Map<Long, ContactValue>, wanted: List<ContactValue>): Plan {
            val kept = wanted.flatMap { it.ids }
            if (kept.any { it !in owned }) throw ContactException("This contact changed on the phone. Reload it and try again.")
            if (kept.size != kept.toSet().size) throw ContactException("Nothing to save.")
            return Plan(
                delete = owned.keys.filter { it !in kept },
                // The computer shows the first row of a group, so an entry equal to it was not edited.
                update = wanted.filter { w -> w.ids.isNotEmpty() && owned.getValue(w.ids[0]).copy(ids = emptyList()) != w.copy(ids = emptyList()) }
                    .flatMap { w -> w.ids.map { it to w } },
                insert = wanted.filter { it.ids.isEmpty() },
            )
        }
    }
    data class Plan(val delete: List<Long>, val update: List<Pair<Long, ContactValue>>, val insert: List<ContactValue>)
}

object ContactPhoto {
    const val MAX = 1_000_000
    /** JPEG bytes, or null to remove the picture. */
    fun parse(m: JsonObject): ByteArray? {
        val s = m.str("data").ifEmpty { return null }
        if (s.length > MAX * 4 / 3 + 8) throw ContactException("That picture is too large.")
        val b = try { java.util.Base64.getDecoder().decode(s) } catch (e: IllegalArgumentException) { throw ContactException("That picture could not be read.") }
        if (b.size < 4 || b[0] != 0xFF.toByte() || b[1] != 0xD8.toByte()) throw ContactException("That picture could not be read.")
        return b
    }
}
