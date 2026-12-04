package link.tether.protocol

/**
 * The phone app's screens use the same rules as the desktop's (desktop/src/lib.js), ported here so
 * both are tested the same way (UiTest mirrors lib.test.js). Plain Kotlin: no Android types.
 */
object Ui {
    /** A run of text, or a link. */
    data class Seg(val text: String, val url: String? = null)

    private val URL = Regex("""https?://[^\s<>"]+""")
    private val TRAIL = Regex("""[.,;:!?)\]}'"]+$""")

    fun linkify(text: String): List<Seg> {
        val out = ArrayList<Seg>()
        var at = 0
        for (m in URL.findAll(text)) {
            val url = m.value.replace(TRAIL, "")
            if (m.range.first > at) out += Seg(text.substring(at, m.range.first))
            out += Seg(url, url)
            at = m.range.first + url.length
        }
        if (at < text.length) out += Seg(text.substring(at))
        return out
    }

    /** How a chat can be answered. */
    data class Mode(val mode: String, val label: String, val note: String)

    /**
     * Ways to answer a chat, best first: through its Google Messages notification when the phone
     * has one ([route] not null; [routeLive] false once that notification was dismissed), and by
     * SMS or group MMS when every member has a phone number.
     */
    fun sendModes(group: Boolean, sms: Boolean, route: Boolean, routeLive: Boolean): List<Mode> {
        val out = ArrayList<Mode>()
        if (route) out += Mode("reply", "Reply via Messages", if (routeLive) "" else "Notification was dismissed; this may not work.")
        if (sms) out += Mode("sms", if (group) "Send as group MMS" else "Send as SMS", if (route) "" else "Carrier rates may apply.")
        return out
    }

    /** Where a new day ([day]) or a new run of messages from one person ([first]) starts. */
    data class Place(val day: Boolean, val first: Boolean)

    /** [dayOf] turns a time into a calendar day in the phone's time zone. */
    fun layout(dates: List<Long>, outs: List<Boolean>, senders: List<String>, dayOf: (Long) -> Long): List<Place> {
        val out = ArrayList<Place>(dates.size)
        for (i in dates.indices) {
            val day = i == 0 || dayOf(dates[i - 1]) != dayOf(dates[i])
            val first = day || outs[i - 1] != outs[i] || senders[i - 1] != senders[i] || dates[i] - dates[i - 1] > 600_000
            out += Place(day, first)
        }
        return out
    }

    fun initials(name: String?): String {
        val w = (name ?: "").replace(Regex("""[^\p{L}\p{N}\s]"""), " ").trim().split(Regex("""\s+""")).filter { it.isNotEmpty() && it[0].isLetter() }
        val s = if (w.size > 1) "" + w.first().first() + w.last().first() else w.firstOrNull()?.take(1) ?: ""
        return s.uppercase()
    }

    /** A steady colour per person, 0 to 359. */
    fun hue(s: String?): Int {
        var h = 7
        (s ?: "").codePoints().forEach { h = (h * 31 + it) % 360 }
        return h
    }

    /** Display form only; what is dialled is never changed by this. */
    fun formatPhone(n: String?): String {
        val s = (n ?: "").replace(Regex("""[^\d+*#]"""), "")
        Regex("""^(\+?1)?(\d{3})(\d{3})(\d{4})$""").find(s)?.let { m ->
            val (cc, a, b, c) = m.destructured
            if (cc.isNotEmpty() || s.length == 10) return (if (cc.isNotEmpty()) "+1 " else "") + "($a) $b-$c"
        }
        if (Regex("""^\d{7}$""").matches(s)) return s.take(3) + "-" + s.drop(3)
        return s.ifEmpty { n ?: "" }
    }

    /** The number to dial, or null when the text is not one. */
    fun dialable(text: String?): String? {
        val s = (text ?: "").replace(Regex("""[\s\-().]"""), "")
        return if (Regex("""^\+?\d{2,15}$""").matches(s)) s else null
    }

    /** Same key for the same number written differently; empty when it is not a full number. */
    fun numberKey(n: String?): String {
        val d = (n ?: "").filter { it.isDigit() }
        val k = if (d.length == 11 && d[0] == '1') d.drop(1) else d
        return if (k.length in 3..15) k else ""
    }

    private val DIGITY = Regex("""^[\d\s\-+().]+$""")

    /** Someone to write to or call: a contact's number, or a typed one ([id] 0). */
    data class Person(val name: String, val number: String, val label: String = "", val id: Long = 0)

    /** Entries whose name contains the text, or whose number contains its digits. */
    fun findPeople(rows: List<Person>, text: String): List<Person> {
        val q = text.trim().lowercase()
        if (q.isEmpty()) return rows
        val digits = if (DIGITY.matches(q)) q.filter { it.isDigit() } else ""
        return rows.filter { it.name.lowercase().contains(q) || (digits.isNotEmpty() && it.number.filter(Char::isDigit).contains(digits)) }
    }

    /** Recipients to offer for what was typed, leaving out those already chosen; a typed number last. */
    fun suggest(people: List<Person>, text: String, chosen: List<Person> = emptyList()): List<Person> {
        val q = text.trim().lowercase()
        if (q.isEmpty()) return emptyList()
        val taken = chosen.map { numberKey(it.number) }.toSet()
        val digits = if (DIGITY.matches(q)) q.filter { it.isDigit() } else ""
        val out = ArrayList<Person>()
        for (p in people) {
            val hit = p.name.lowercase().contains(q) || (digits.isNotEmpty() && p.number.filter(Char::isDigit).contains(digits))
            if (hit && numberKey(p.number) !in taken && dialable(p.number) != null) out += p
            if (out.size >= 8) break
        }
        val typed = dialable(text)
        if (typed != null && numberKey(typed) !in taken && out.none { it.number.filter(Char::isDigit).contains(typed.filter(Char::isDigit)) })
            out += Person("", typed, "new number")
        return out
    }

    private val KINDS = mapOf("incoming" to "Incoming", "outgoing" to "Outgoing", "missed" to "Missed", "declined" to "Declined",
        "blocked" to "Blocked", "voicemail" to "Voicemail", "other" to "Call")

    /** "Incoming · 3 min". */
    fun callKind(type: String, seconds: Long): String {
        val s = seconds
        val len = if (s >= 3600) "${s / 3600} h ${(s % 3600) / 60} min" else if (s >= 60) "${s / 60} min" else "$s s"
        return (KINDS[type] ?: "Call") + if (s > 0) " · $len" else ""
    }

    /** A running call's length, "4:05" or "1:02:03". */
    fun clock(ms: Long): String {
        val s = maxOf(0, ms / 1000)
        fun p(x: Long) = x.toString().padStart(2, '0')
        return if (s >= 3600) "${s / 3600}:${p(s / 60 % 60)}:${p(s % 60)}" else "${s / 60}:${p(s % 60)}"
    }

    /** What the contact rules need of a contact; the app maps its own contacts to this. */
    data class Card(val id: Long, val name: String, val company: String = "", val phones: List<String> = emptyList(),
                    val emails: List<String> = emptyList(), val editable: Boolean = true)

    /** Contacts whose name, company, e-mail or number matches, as the desktop's findContacts(). */
    fun <T> findContacts(list: List<T>, text: String, card: (T) -> Card): List<T> {
        val q = text.trim().lowercase()
        if (q.isEmpty()) return list
        val digits = if (DIGITY.matches(q)) q.filter { it.isDigit() } else ""
        return list.filter { x ->
            val c = card(x)
            "${c.name} ${c.company}".lowercase().contains(q) || c.emails.any { it.lowercase().contains(q) } ||
                (digits.isNotEmpty() && c.phones.any { it.filter(Char::isDigit).contains(digits) })
        }
    }

    private val PHONE_OK = Regex("^[\\d+\\-() .*#,;/x]*\\d[\\d+\\-() .*#,;/x]*$")
    private val MAIL_OK = Regex("^[^\\s@]+@[^\\s@]+$")

    /** The first problem worth showing before saving a contact, or "". */
    fun contactProblem(first: String, last: String, company: String, phones: List<String>, emails: List<String>): String {
        phones.firstOrNull { it.isNotBlank() && !PHONE_OK.matches(it) }?.let { return "\"$it\" is not a phone number." }
        emails.firstOrNull { it.isNotBlank() && !MAIL_OK.matches(it.trim()) }?.let { return "\"$it\" is not an e-mail address." }
        if ((listOf(first, last, company) + phones + emails).none { it.isNotBlank() }) return "Enter a name or a number."
        return ""
    }

    /** Groups of contacts that look like one person: a shared number or the same full name. Only changeable ones. */
    fun <T> findDuplicates(list: List<T>, card: (T) -> Card): List<List<T>> {
        val up = IntArray(list.size) { it }
        fun root(i: Int): Int { var r = i; while (up[r] != r) r = up[r]; up[i] = r; return r }
        val seen = HashMap<String, Int>()
        fun link(k: String, i: Int) { val j = seen[k]; if (j != null) up[root(i)] = root(j) else seen[k] = i }
        list.forEachIndexed { i, x ->
            val c = card(x)
            c.phones.forEach { p -> numberKey(p).takeIf { it.isNotEmpty() }?.let { link("n$it", i) } }
            val name = c.name.trim().lowercase().replace(Regex("\\s+"), " ")
            // One word is too often two different people.
            if (name.contains(' ') && !DIGITY.matches(name)) link("a$name", i)
        }
        val groups = LinkedHashMap<Int, MutableList<T>>()
        list.forEachIndexed { i, x -> if (card(x).editable) groups.getOrPut(root(i)) { ArrayList() } += x }
        return groups.values.filter { it.size in 2..10 }
    }

    /** The heading a contact is listed under: its first letter, or "#". */
    fun letter(name: String): String {
        val l = name.trim().firstOrNull()?.uppercaseChar() ?: return "#"
        return if (l.isLetter()) l.toString() else "#"
    }
}
