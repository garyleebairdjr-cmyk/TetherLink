package link.tether.protocol

/**
 * Decides which conversation a Google Messages notification belongs to, so a reply typed in
 * that conversation can go through the notification. A wrong answer would send a message to
 * the wrong person, so anything ambiguous returns null.
 */
object Routes {
    data class Incoming(val thread: Long, val body: String, val date: Long, val sender: String)

    const val WINDOW_MS = 10 * 60 * 1000L

    /**
     * [text] and [time] are from the newest message in the notification, [recent] the newest
     * incoming messages of each conversation, [senderName] the notification's sender and
     * [nameOf] resolves an address to a contact name (or null).
     */
    fun match(text: String, time: Long, senderName: String, recent: List<Incoming>, nameOf: (String) -> String?): Long? {
        val want = norm(text)
        if (want.isEmpty()) return null
        val hits = recent.filter { norm(it.body) == want && kotlin.math.abs(it.date - time) <= WINDOW_MS }
        // Equal texts in two conversations ("ok") are told apart only by a known sender, never by guessing.
        val threads = hits.map { it.thread }.distinct()
        val named = hits.filter { h -> sameSender(senderName, h.sender, nameOf(h.sender)) }.map { it.thread }.distinct()
        return when {
            named.size == 1 && threads.size == 1 -> named[0]
            named.size == 1 && hits.none { it.thread != named[0] && nameOf(it.sender) == null } -> named[0]
            else -> null
        }
    }

    private fun sameSender(shown: String, address: String, contact: String?): Boolean {
        if (contact != null && norm(contact) == norm(shown)) return true
        if (norm(shown) == norm(address)) return norm(shown).isNotEmpty()
        val a = digits(shown); val b = digits(address)
        // Only treat the shown name as a number if it looks like one.
        return shown.none { it.isLetter() } && a.length >= 7 && b.length >= 7 && a.takeLast(10) == b.takeLast(10)
    }
    private fun digits(s: String) = s.filter { it in '0'..'9' }
    private fun norm(s: String) = s.trim().replace(Regex("\\s+"), " ").lowercase()
}
