package link.tether.app

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.service.notification.NotificationListenerService
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.serialization.json.*
import link.tether.protocol.Notifs
import link.tether.protocol.Notifs.Note
import link.tether.protocol.Notifs.Rule
import java.io.File

/** A notification that has gone, and how. Sign-in codes are kept without their text. */
data class Past(val note: Note, val ended: Long, val how: String, val kind: String = note.kind)

/**
 * The phone's notifications for the Notifications tab: what is showing now, auto-dismiss rules
 * made on the phone, what was learned for suggestions (counts only, as on the computer), and a
 * short history. Fed by [NotifService]; everything stays in the app's private files, which are
 * not backed up.
 */
object NotifCenter {
    val live = mutableStateListOf<Note>()
    val history = mutableStateListOf<Past>()
    var rules by mutableStateOf<List<Rule>>(emptyList())
    var keepHistory by mutableStateOf(true)
    /** Moves when what was learned changes. */
    var learned by mutableIntStateOf(0)
    var patterns = Notifs.Patterns()
    private val main = Handler(Looper.getMainLooper())
    private val sweeper = Notifs.Sweeper()
    /** What Tether Link on this phone did to a notification, so its removal is put down to that. */
    private val doing = HashMap<String, String>()
    private var dir: File? = null
    private var started = false
    const val DAYS = 7
    const val MAX = 300

    @Synchronized fun start(c: Context) {
        if (started) return
        started = true
        if (Demo.on) return demo()
        dir = c.applicationContext.filesDir
        val p = c.getSharedPreferences("notifs", Context.MODE_PRIVATE)
        rules = runCatching { Notifs.rulesFromJson(Json.parseToJsonElement(p.getString("rules", "[]")!!).jsonArray) }.getOrDefault(emptyList())
        keepHistory = p.getBoolean("history", true)
        patterns = runCatching { Notifs.Patterns.fromJson(Json.parseToJsonElement(File(dir, "notif_patterns.json").readText()).jsonObject) }.getOrDefault(Notifs.Patterns())
        val cut = System.currentTimeMillis() - DAYS * 86_400_000L
        runCatching { Json.parseToJsonElement(File(dir, "notif_history.json").readText()).jsonArray.mapNotNull { past(it.jsonObject) }.filter { it.ended >= cut } }
            .onSuccess { history.addAll(it) }
        NotifService.instance?.resend()
    }
    /** Demo mode starts again with each scene. */
    fun reset() { started = false; live.clear(); history.clear(); rules = emptyList(); patterns = Notifs.Patterns(); doing.clear() }

    // --- From the listener (its own thread) ----------------------------------------------------

    fun posted(n: Note) {
        if (Demo.on) return
        synchronized(this) { patterns.posted(n) }
        savePatterns()
        main.post {
            val i = live.indexOfFirst { it.key == n.key }
            if (i >= 0) live[i] = n else live.add(0, n)
            learned++
            // Rules are checked once it is in the list.
            NotifService.instance?.later { sweep() }
        }
    }

    fun removed(key: String, reason: Int) {
        if (Demo.on) return
        val ours = synchronized(this) { doing.remove(key) }
        val how = ours ?: when (reason) {
            NotificationListenerService.REASON_CLICK -> "opened"
            NotificationListenerService.REASON_CANCEL, NotificationListenerService.REASON_CANCEL_ALL -> "dismissed"
            NotificationListenerService.REASON_LISTENER_CANCEL, NotificationListenerService.REASON_LISTENER_CANCEL_ALL -> "computer"
            NotificationListenerService.REASON_SNOOZED -> "snoozed"
            else -> "app"
        }
        synchronized(this) {
            when (how) {
                "opened" -> patterns.acted(key, "open")
                "dismissed", "removed" -> patterns.acted(key, "dismiss")
                "auto" -> patterns.acted(key, "auto")
                "replied" -> {}
                else -> patterns.removed(key, System.currentTimeMillis())
            }
        }
        savePatterns()
        main.post {
            val n = live.firstOrNull { it.key == key } ?: return@post
            live.remove(n)
            remember(n, how)
            learned++
        }
    }

    /** Dismisses what a rule says is due; called after each post and every minute. */
    fun sweep() {
        val keys = synchronized(this) { sweeper.sweep(live.toList(), rules, System.currentTimeMillis()) }
        keys.forEach { k -> synchronized(this) { doing[k] = "auto" }; NotifService.instance?.cancel(k) }
    }

    // --- From the tab ------------------------------------------------------------------------

    /** Returns a suggestion row worth offering, as the computer does after a dismiss by hand. */
    fun dismiss(key: String): Notifs.Row? {
        val g = synchronized(this) { doing[key] = "removed"; patterns.acted(key, "dismiss") }
        if (Demo.on) demoGone(key, "removed") else NotifService.instance?.cancel(key)
        val row = g?.let { synchronized(this) { patterns.row(it) } } ?: return null
        return row.takeIf { it.suggest != null && Notifs.ruleFor(rules, row.pkg, row.kind) == null }
    }

    fun dismissAll() {
        if (Demo.on) { live.toList().forEach { demoGone(it.key, "removed") }; return }
        synchronized(this) { live.forEach { doing[it.key] = "removed"; patterns.acted(it.key, "dismiss") } }
        NotifService.instance?.cancelAll()
    }

    /** Opens the notification's own screen in its app; false if it has none. */
    fun open(c: Context, n: Note): Boolean {
        synchronized(this) { patterns.acted(n.key, "open") }
        savePatterns()
        if (Demo.on) return true
        val item = NotifService.shown[n.key]
        // Android 14 and later start another app's screen from a notification only when the sender says so.
        val opts = if (android.os.Build.VERSION.SDK_INT >= 34) android.app.ActivityOptions.makeBasic()
            .setPendingIntentBackgroundActivityStartMode(android.app.ActivityOptions.MODE_BACKGROUND_ACTIVITY_START_ALLOWED).toBundle() else null
        val ok = runCatching { item?.open?.send(c, 0, null, null, null, null, opts); item?.open != null }.getOrDefault(false) ||
            runCatching { c.packageManager.getLaunchIntentForPackage(n.pkg)?.let { c.startActivity(it.addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK)); true } ?: false }.getOrDefault(false)
        return ok
    }

    /** Uses the notification's own reply; returns an error in words, or "". */
    fun reply(c: Context, n: Note, text: String): String {
        synchronized(this) { patterns.acted(n.key, "reply") }
        savePatterns()
        if (Demo.on) return ""
        val a = NotifService.shown[n.key]?.reply ?: return "This notification can no longer be answered."
        synchronized(this) { doing[n.key] = "replied" }
        val (state, err) = NotifService.reply(c, a, text)
        return if (state == "failed") err else ""
    }

    /** Marks something done from elsewhere in the app (a chat or call opened from it). */
    fun used(key: String) { synchronized(this) { patterns.acted(key, "open") }; savePatterns() }

    fun setRule(c: Context, kind: String, pkg: String, app: String, after: Int?) {
        rules = Notifs.withRule(rules, kind, pkg, app, after)
        if (!Demo.on) c.getSharedPreferences("notifs", Context.MODE_PRIVATE).edit().putString("rules", Notifs.rulesToJson(rules).toString()).apply()
        NotifService.instance?.later { sweep() }
    }

    fun setKeepHistory(c: Context, on: Boolean) {
        keepHistory = on
        c.getSharedPreferences("notifs", Context.MODE_PRIVATE).edit().putBoolean("history", on).apply()
        if (!on) clearHistory()
    }
    fun clearHistory() { history.clear(); saveHistory() }
    fun forgetLearned() { synchronized(this) { patterns.clear() }; savePatterns(); learned++ }
    fun rows(): List<Notifs.Row> = synchronized(this) { patterns.rows() }

    // --- Files ---------------------------------------------------------------------------------

    private fun remember(n: Note, how: String) {
        if (!keepHistory) return
        val kept = if (n.kind == "codes") n.copy(text = "Code not kept") else n
        history.add(0, Past(kept, System.currentTimeMillis(), how, n.kind))
        val cut = System.currentTimeMillis() - DAYS * 86_400_000L
        history.removeAll { it.ended < cut }
        while (history.size > MAX) history.removeAt(history.size - 1)
        saveHistory()
    }

    private fun saveHistory() {
        val d = dir ?: return
        val a = buildJsonArray { history.forEach { p -> addJsonObject {
            put("key", p.note.key); put("pkg", p.note.pkg); put("app", p.note.app); put("title", p.note.title); put("text", p.note.text)
            put("time", p.note.time); put("category", p.note.category); put("channel", p.note.channel); put("number", p.note.number)
            put("ended", p.ended); put("how", p.how); put("kind", p.kind)
        } } }.toString()
        Thread { synchronized(NotifCenter) { runCatching { File(d, "notif_history.json").writeText(a) } } }.start()
    }
    private fun past(o: JsonObject): Past? {
        fun s(k: String) = o[k]?.jsonPrimitive?.contentOrNull ?: ""
        fun l(k: String) = o[k]?.jsonPrimitive?.longOrNull ?: 0L
        if (s("key").isEmpty()) return null
        return Past(Note(s("key"), s("pkg"), s("app"), s("title"), s("text"), l("time"), s("category"), s("channel"), s("number")), l("ended"), s("how")).let { if (s("kind").isNotEmpty()) it.copy(kind = s("kind")) else it }
    }

    private var saving = false
    private fun savePatterns() {
        val d = dir ?: return
        synchronized(this) { if (saving) return; saving = true }
        // Written at most every few seconds.
        main.postDelayed({
            val text = synchronized(this) { saving = false; patterns.toJson().toString() }
            Thread { runCatching { File(d, "notif_patterns.json").writeText(text) } }.start()
        }, 3000)
    }

    // --- Demo -----------------------------------------------------------------------------------

    private fun demo() {
        val f = Demo.fixture ?: return
        val now = System.currentTimeMillis()
        fun JsonObject.s(k: String) = this[k]?.jsonPrimitive?.contentOrNull ?: ""
        fun JsonObject.b(k: String) = this[k]?.jsonPrimitive?.booleanOrNull ?: false
        val notes = f["notifications"]!!.jsonArray.map { val o = it.jsonObject
            Note(o.s("key"), o.s("pkg"), o.s("app"), o.s("title"), o.s("text"), now - o["ago"]!!.jsonPrimitive.long * 60_000, o.s("category"), "",
                o.s("number"), o["thread"]?.jsonPrimitive?.longOrNull, o.b("reply"), o.b("open")) }
        live.addAll(notes.sortedByDescending { it.time })
        rules = f["rules"]!!.jsonArray.map { val o = it.jsonObject; Rule(o.s("kind"), o.s("pkg"), o.s("app"), o["after"]!!.jsonPrimitive.int) }
        patterns = Notifs.Patterns().apply {
            f["patterns"]!!.jsonArray.forEach { e -> val o = e.jsonObject
                fun i(k: String) = o[k]?.jsonPrimitive?.intOrNull ?: 0
                groups["${o.s("pkg")}|${o.s("kind")}"] = Notifs.Tally(o.s("app"), i("seen"), 0, i("cleared"), i("quick"), i("opened"), i("replied"), i("auto"),
                    i("cleared") * (o["avgMinutes"]?.jsonPrimitive?.longOrNull ?: 0) * 60_000L, now)
            }
        }
        // A short history: the same fictional notifications, earlier, ended in different ways.
        val hows = listOf("opened", "removed", "auto", "app", "dismissed", "replied")
        history.addAll(notes.mapIndexed { i, n -> val t = n.time - 26 * 3_600_000L
            Past(if (n.kind == "codes") n.copy(key = "h$i", text = "Code not kept", time = t) else n.copy(key = "h$i", time = t), t + (i + 1) * 300_000L, hows[i % hows.size], n.kind) }
            .sortedByDescending { it.ended })
    }
    private fun demoGone(key: String, how: String) {
        val n = live.firstOrNull { it.key == key } ?: return
        live.remove(n); remember(n, how); learned++
    }

    /** Words for how a notification ended. */
    fun howLabel(how: String) = when (how) {
        "opened" -> "Opened"
        "removed" -> "Dismissed in Tether Link"
        "dismissed" -> "Dismissed on the phone"
        "auto" -> "Auto-dismissed"
        "replied" -> "Replied"
        "computer" -> "Dismissed from the computer"
        "snoozed" -> "Snoozed"
        else -> "Cleared by the app"
    }
}
