package link.tether.protocol

import kotlinx.serialization.json.*

/**
 * The phone's Notifications tab follows the desktop's rules: kinds from desktop/src-tauri/src/kinds.rs,
 * learned suggestions from patterns.rs, rules and links from desktop/src/lib.js. Tested with their cases.
 */
object Notifs {
    /** One notification, as the phone's listener sees it. */
    data class Note(
        val key: String, val pkg: String, val app: String, val title: String, val text: String, val time: Long,
        val category: String = "", val channel: String = "", val number: String = "", val thread: Long? = null,
        val reply: Boolean = false, val open: Boolean = false,
    ) { val kind by lazy { kind(pkg, category, channel, title, text) } }

    /** Key, name and a short note, in the order shown. */
    val KINDS = listOf(
        Triple("codes", "Sign-in codes", "One-time codes and verification texts."),
        Triple("messages", "Messages", "Texts and chat apps. Replying through Google Messages may stop working once its notification is gone."),
        Triple("calls", "Calls and voicemail", "Missed calls and voicemail."),
        Triple("email", "Email", ""),
        Triple("social", "Social", "Likes, follows, comments and posts."),
        Triple("deliveries", "Orders and deliveries", "Shipping, delivery and ride updates."),
        Triple("promotions", "Offers and promotions", "Sales, deals, coupons and suggestions."),
        Triple("calendar", "Calendar and reminders", "Events, reminders and alarms."),
        Triple("news", "News", ""),
        Triple("media", "Music and video", ""),
        Triple("system", "Phone and system", "Updates, battery, backups and other phone housekeeping."),
        Triple("other", "Everything else", ""),
    )
    fun label(kind: String) = KINDS.firstOrNull { it.first == kind }?.second ?: "Everything else"

    val SMS_APPS = setOf("com.google.android.apps.messaging", "com.samsung.android.messaging", "com.android.mms")
    private val CHAT_APPS = setOf("com.whatsapp", "com.whatsapp.w4b", "org.telegram.messenger", "org.thoughtcrime.securesms", "com.facebook.orca", "com.discord", "com.Slack",
        "com.microsoft.teams", "com.viber.voip", "jp.naver.line.android", "com.google.android.apps.dynamite", "com.skype.raider", "com.kakao.talk", "com.wire",
        "im.vector.app", "com.snapchat.android")
    private val DIALERS = setOf("com.google.android.dialer", "com.samsung.android.dialer", "com.android.dialer", "com.android.server.telecom", "com.android.phone", "com.google.android.apps.googlevoice")
    private val MAIL_APPS = setOf("com.google.android.gm", "com.microsoft.office.outlook", "com.samsung.android.email.provider", "com.yahoo.mobile.client.android.mail", "ch.protonmail.android", "com.fsck.k9", "me.proton.android.mail")
    private val SOCIAL_APPS = setOf("com.facebook.katana", "com.instagram.android", "com.twitter.android", "com.zhiliaoapp.musically", "com.reddit.frontpage", "com.linkedin.android",
        "com.pinterest", "com.tumblr", "org.joinmastodon.android", "xyz.blueskyweb.app", "com.instagram.barcelona", "com.nextdoor")
    private val SHOP_APPS = setOf("com.amazon.mShop.android.shopping", "com.ups.mobile.android", "com.fedex.ida.android", "gov.usps.mobile", "com.dhl.exp.dhlmobile", "com.dd.doordash",
        "com.ubercab", "com.ubercab.eats", "com.instacart.client", "me.lyft.android", "com.grubhub.android", "com.contextlogic.wish", "com.einnovation.temu")
    private val CALENDAR_APPS = setOf("com.google.android.calendar", "com.samsung.android.calendar", "com.google.android.deskclock", "com.sec.android.app.clockpackage", "com.google.android.apps.tasks", "com.google.android.keep")
    private val NEWS_APPS = setOf("com.google.android.apps.magazines", "flipboard.app", "com.cnn.mobile.android.phone", "bbc.mobile.news.ww", "com.nytimes.android", "com.apple.android.news", "com.foxnews.android", "com.microsoft.amp.apps.bingnews")
    private val MEDIA_APPS = setOf("com.spotify.music", "com.google.android.apps.youtube.music", "com.google.android.youtube", "com.netflix.mediaclient", "com.amazon.mp3", "com.pandora.android", "com.soundcloud.android", "au.com.shiftyjelly.pocketcasts")

    private fun has(s: String, words: List<String>) = words.any { s.contains(it) }

    /** A run of 4 to 8 digits that stands alone, like 482913 or G-482913, but not 1,250.00. */
    fun codeNumber(s: String): Boolean {
        var i = 0
        fun joined(c: Char?) = c != null && (c.isLetterOrDigit() || c in ".,/:")
        // A full stop or comma after the digits ends a sentence unless a digit follows ("482913." but not "1,250.00").
        fun joinedAfter(j: Int) = s.getOrNull(j).let { c -> c != null && (c.isLetterOrDigit() || c == '/' || (c in ".,:" && s.getOrNull(j + 1)?.isDigit() == true)) }
        while (i < s.length) {
            if (s[i].isDigit()) {
                val start = i
                while (i < s.length && s[i].isDigit()) i++
                if (i - start in 4..8 && !joined(s.getOrNull(start - 1)) && !joinedAfter(i)) return true
            } else i++
        }
        return false
    }

    /** What kind of notification this is; one of [KINDS]. */
    fun kind(pkg: String, category: String, channel: String, title: String, text: String): String {
        val cat = category.lowercase(); val chan = channel.lowercase()
        val t = "${title.lowercase()} ${text.lowercase()}"
        if (has(t, listOf("code", "otp", "passcode", "verif", "one-time", "one time", "2fa", "two-factor", "sign-in", "login", "log in", "pin ")) && codeNumber(t)) return "codes"
        if (cat == "call" || cat == "missed_call" || pkg in DIALERS || has(chan, listOf("voicemail", "missed"))) return "calls"
        if (cat == "msg" || pkg in SMS_APPS || pkg in CHAT_APPS) return "messages"
        if (cat == "email" || pkg in MAIL_APPS) return "email"
        if (cat == "promo" || cat == "recommendation") return "promotions"
        if (has(t, listOf("out for delivery", "delivered", "has shipped", "shipped", "on its way", "on the way", "arriving", "tracking", "your order", "your package", "your driver", "picked up", "order is ready"))
            || has(chan, listOf("order", "delivery", "shipment", "tracking", "trip", "ride"))) return "deliveries"
        if (has(chan, listOf("promo", "marketing", "offer", "deal", "recommend", "suggest", "campaign"))
            || has(t, listOf("% off", "sale ends", "flash sale", "limited time", "coupon", "promo code", "deal of the day", "free shipping", "don't miss", "last chance"))) return "promotions"
        if (cat == "social" || pkg in SOCIAL_APPS) return "social"
        if (pkg in SHOP_APPS) return "promotions"
        if (cat in setOf("event", "reminder", "alarm", "stopwatch") || pkg in CALENDAR_APPS || has(chan, listOf("reminder", "calendar", "event"))) return "calendar"
        if (pkg in NEWS_APPS || has(chan, listOf("news", "breaking", "headline"))) return "news"
        if (cat == "transport" || pkg in MEDIA_APPS) return "media"
        if (cat in setOf("sys", "status", "service", "progress", "err", "location_sharing", "workout") || pkg == "android" || pkg.startsWith("com.android.")
            || pkg.startsWith("com.google.android.gms") || pkg.startsWith("com.samsung.android.lool")) return "system"
        return "other"
    }

    // --- Auto-dismiss rules -----------------------------------------------------------------

    /** [after] in minutes; -1 keeps, even when another rule would clear it. Empty kind or pkg means any. */
    data class Rule(val kind: String, val pkg: String, val app: String, val after: Int)

    val AFTER = listOf(-1 to "Keep", 0 to "Right away", 5 to "After 5 min", 15 to "After 15 min", 60 to "After 1 hour", 240 to "After 4 hours", 1440 to "After 1 day")
    fun afterLabel(m: Int) = AFTER.firstOrNull { it.first == m }?.second ?: "After $m min"

    /** The rule for this app and kind: app and kind, then app, then kind. */
    fun ruleFor(rules: List<Rule>, pkg: String, kind: String): Rule? =
        rules.firstOrNull { it.pkg == pkg && it.kind == kind } ?: rules.firstOrNull { it.pkg == pkg && it.kind.isEmpty() }
            ?: rules.firstOrNull { it.pkg.isEmpty() && it.kind == kind }

    /** Rules with this one added, or replacing the one for the same app and kind; [after] null removes it. */
    fun withRule(rules: List<Rule>, kind: String, pkg: String, app: String, after: Int?): List<Rule> {
        val rest = rules.filterNot { it.kind == kind && it.pkg == pkg }
        return if (after == null) rest else rest + Rule(kind, pkg, app, after)
    }

    /** When this notification should be dismissed, in ms; null keeps it. */
    fun due(rules: List<Rule>, n: Note): Long? {
        val r = ruleFor(rules, n.pkg, n.kind) ?: return null
        return if (r.after >= 0) n.time + r.after * 60_000L else null
    }

    /** Asks to dismiss once per notification; one the phone will not clear is asked again only after ten minutes. */
    class Sweeper {
        private val asked = HashMap<String, Pair<Long, Long>>()
        fun sweep(notes: List<Note>, rules: List<Rule>, now: Long): List<String> {
            asked.keys.retainAll(notes.map { it.key }.toSet())
            if (rules.isEmpty()) return emptyList()
            return notes.mapNotNull { n ->
                val d = due(rules, n) ?: return@mapNotNull null
                if (d > now) return@mapNotNull null
                val a = asked[n.key]
                if (a != null && a.first == n.time && now - a.second < 600_000) return@mapNotNull null
                asked[n.key] = n.time to now
                n.key
            }
        }
    }

    fun rulesToJson(l: List<Rule>) = buildJsonArray { l.forEach { r -> addJsonObject { put("kind", r.kind); put("pkg", r.pkg); put("app", r.app); put("after", r.after) } } }
    fun rulesFromJson(a: JsonArray) = a.mapNotNull { e -> (e as? JsonObject)?.let { o -> Rule(o.str("kind"), o.str("pkg"), o.str("app"), o["after"]?.jsonPrimitive?.intOrNull ?: return@mapNotNull null) } }

    // --- Where a notification can take you ---------------------------------------------------

    data class Chat(val id: Long, val title: String, val addresses: List<String>, val group: Boolean)
    /** [to]: chat, text, call, calls or phone. */
    data class Link(val to: String, val label: String, val thread: Long? = null, val number: String? = null)

    /** Where a notification can take you, best first, as the desktop's notifLinks(). [numberOf] finds a contact's number by name. */
    fun links(n: Note, threads: List<Chat>, numberOf: (String) -> String = { "" }): List<Link> {
        val out = ArrayList<Link>()
        val sms = n.pkg in SMS_APPS
        val calls = n.kind == "calls"
        fun solo(num: String) = threads.firstOrNull { !it.group && it.addresses.size == 1 && Ui.numberKey(it.addresses[0]) == Ui.numberKey(num) }
        val number = (listOf(n.number, n.title) + if (calls) listOf(n.text) else emptyList())
            .firstNotNullOfOrNull { s -> Ui.dialable(s) ?: if (s.isNotEmpty()) Ui.dialable(numberOf(s.trim())) else null } ?: ""
        var thread = threads.firstOrNull { it.id == n.thread }
        if (thread == null && sms) thread = (if (number.isNotEmpty()) solo(number) else null) ?: threads.firstOrNull { it.title.isNotEmpty() && it.title == n.title }
        if (thread != null) out += Link("chat", "Open chat", thread = thread.id)
        else if (sms && number.isNotEmpty()) out += Link("text", "Open chat", number = number)
        if (calls) {
            if (number.isNotEmpty()) {
                out += Link("call", "Call back", number = number)
                val t = solo(number)
                out += if (t != null) Link("chat", "Open chat", thread = t.id) else Link("text", "Text", number = number)
            } else out += Link("calls", "Calls")
        } else if (!sms && n.kind == "messages" && number.isNotEmpty()) {
            // Another chat app: the texting chat with the same person is the next best thing.
            val t = solo(number)
            out += if (t != null) Link("chat", "Text chat", thread = t.id) else Link("text", "Text instead", number = number)
        }
        if (n.open) out += Link("phone", "Open in ${n.app}")
        return out
    }

    // --- What was learned, for suggestions ---------------------------------------------------

    /** Counts per app and kind; never titles or text. */
    data class Tally(var app: String = "", var seen: Int = 0, var dismissed: Int = 0, var cleared: Int = 0, var quick: Int = 0,
                     var opened: Int = 0, var replied: Int = 0, var auto: Int = 0, var livedMs: Long = 0, var last: Long = 0)
    data class Suggestion(val after: Int, val reason: String)
    data class Row(val pkg: String, val kind: String, val app: String, val tally: Tally, val suggest: Suggestion?)

    /** How notifications are handled, per app and kind, as the desktop's patterns.rs. */
    class Patterns {
        val groups = sortedMapOf<String, Tally>()
        private class Recent(val time: Long, val group: String, var acted: Boolean)
        private val recent = LinkedHashMap<String, Recent>()

        fun posted(n: Note) {
            if (recent[n.key]?.time == n.time) return
            val g = "${n.pkg}|${n.kind}"
            val t = groups.getOrPut(g) { Tally() }
            t.app = n.app.take(100); t.seen++; t.last = maxOf(t.last, n.time)
            recent[n.key] = Recent(n.time, g, false)
            if (recent.size > 2000) { val cut = recent.values.map { it.time }.sorted()[recent.size - 1500]; recent.values.removeAll { it.time < cut } }
        }

        /** Done from Tether Link or on the phone: dismiss, open, reply or auto. */
        fun acted(key: String, how: String): String? {
            val r = recent[key] ?: return null
            val first = !r.acted
            r.acted = true
            val t = groups.getOrPut(r.group) { Tally() }
            when (how) {
                "dismiss" -> if (first) t.dismissed++
                "auto" -> if (first) t.auto++
                "open" -> t.opened++
                "reply" -> t.replied++
            }
            return r.group
        }

        /** It left the phone without anything done to it. */
        fun removed(key: String, now: Long) {
            val r = recent[key] ?: return
            if (r.acted) return
            r.acted = true
            val lived = maxOf(0, now - r.time)
            val t = groups.getOrPut(r.group) { Tally() }
            t.cleared++; t.livedMs += lived
            if (lived < QUICK_MS) t.quick++
        }

        fun rows(): List<Row> = groups.entries.sortedWith(compareByDescending<Map.Entry<String, Tally>> { it.value.seen }.thenBy { it.key }).map { row(it.key) }
        fun row(g: String): Row {
            val t = groups[g] ?: Tally()
            val pkg = g.substringBeforeLast('|'); val kind = g.substringAfterLast('|', "other")
            return Row(pkg, kind, t.app, t, suggest(kind, t))
        }
        fun clear() { groups.clear(); recent.clear() }

        fun toJson() = buildJsonObject {
            putJsonObject("groups") {
                groups.forEach { (g, t) -> putJsonObject(g) {
                    put("app", t.app); put("seen", t.seen); put("dismissed", t.dismissed); put("cleared", t.cleared); put("quick", t.quick)
                    put("opened", t.opened); put("replied", t.replied); put("auto", t.auto); put("lived_ms", t.livedMs); put("last", t.last)
                } }
            }
            putJsonObject("recent") { recent.forEach { (k, r) -> putJsonObject(k) { put("time", r.time); put("group", r.group); put("acted", r.acted) } } }
        }
        companion object {
            fun fromJson(o: JsonObject) = Patterns().apply {
                (o["groups"] as? JsonObject)?.forEach { (g, e) -> val t = e as? JsonObject ?: return@forEach
                    fun i(k: String) = t[k]?.jsonPrimitive?.intOrNull ?: 0
                    fun l(k: String) = t[k]?.jsonPrimitive?.longOrNull ?: 0L
                    groups[g] = Tally(t.str("app"), i("seen"), i("dismissed"), i("cleared"), i("quick"), i("opened"), i("replied"), i("auto"), l("lived_ms"), l("last"))
                }
                (o["recent"] as? JsonObject)?.forEach { (k, e) -> val r = e as? JsonObject ?: return@forEach
                    recent[k] = Recent(r["time"]?.jsonPrimitive?.longOrNull ?: 0, r.str("group"), r["acted"]?.jsonPrimitive?.booleanOrNull ?: false)
                }
            }
        }
    }

    private const val QUICK_MS = 120_000L
    private const val ENOUGH = 5

    /** An auto-dismiss time this history points to, with the reason in plain words; null when it is not clear. */
    fun suggest(kind: String, t: Tally): Suggestion? {
        // Calls and messages matter too much to guess about.
        if (kind == "calls" || kind == "messages") return null
        val used = t.opened + t.replied
        if (kind == "codes" && t.seen >= 3 && used == 0) return Suggestion(15, "${t.seen} codes so far. A code is only useful for a few minutes.")
        if (t.seen < ENOUGH || used * 10 > t.seen) return null
        val gone = t.dismissed + t.cleared
        if (gone * 10 < t.seen * 8) return null
        val fast = t.dismissed + t.quick
        val avg = if (t.cleared > 0) t.livedMs / t.cleared / 60_000 else 0
        val none = if (used == 0) "opened none" else "rarely opened any"
        if (fast * 10 >= t.seen * 8) return Suggestion(0, "You cleared $gone of ${t.seen} and $none, usually within two minutes.")
        val (after, whenText) = if (avg < 60) 60 to "within an hour" else if (avg < 240) 240 to "within a few hours" else 1440 to "within a day"
        return Suggestion(after, "You cleared $gone of ${t.seen} and $none, usually $whenText.")
    }

}
