package link.tether.app

import android.app.Notification
import android.app.PendingIntent
import android.app.RemoteInput
import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import kotlinx.serialization.json.*
import link.tether.protocol.Notifs
import link.tether.protocol.Routes
import java.util.concurrent.ConcurrentHashMap

class NotifService : NotificationListenerService() {
    private val thread = HandlerThread("notif").apply { start() }
    private val handler = Handler(thread.looper)

    override fun onListenerConnected() {
        instance = this
        NotifCenter.start(this)
        resend()
        handler.postDelayed(sweep, 60_000)
    }
    /** The phone's own auto-dismiss rules are checked every minute. */
    private val sweep = object : Runnable { override fun run() { NotifCenter.sweep(); handler.postDelayed(this, 60_000) } }
    fun resend() = handler.post { try { activeNotifications?.forEach { posted(it) } } catch (_: SecurityException) {} }
    fun cancel(key: String) = handler.post { try { cancelNotification(key) } catch (_: SecurityException) {} }
    fun cancelAll() = handler.post { try { cancelAllNotifications() } catch (_: SecurityException) {} }
    fun later(f: () -> Unit) = handler.post(f)
    override fun onListenerDisconnected() { instance = null }
    override fun onDestroy() { instance = null; handler.removeCallbacks(sweep); thread.quitSafely() }
    override fun onNotificationPosted(n: StatusBarNotification) { handler.post { posted(n) } }
    override fun onNotificationRemoved(n: StatusBarNotification, ranking: RankingMap?, reason: Int) {
        handler.post { NotifCenter.removed(n.key, reason) }
        onNotificationRemoved(n)
    }
    override fun onNotificationRemoved(n: StatusBarNotification) {
        handler.post {
            handler.removeCallbacksAndMessages(n.key)
            shown.remove(n.key)
            // Keep the reply action: it often still works after the notification is dismissed.
            routes.values.filter { it.key == n.key }.forEach { it.live = false }
            LinkService.post { buildJsonObject { put("t", "notif.removed"); put("key", n.key) } }
            LinkService.post { routesJson() }
        }
    }

    private fun posted(s: StatusBarNotification) {
        val n = s.notification ?: return
        if (s.packageName == packageName || n.flags and (Notification.FLAG_ONGOING_EVENT or Notification.FLAG_GROUP_SUMMARY or Notification.FLAG_FOREGROUND_SERVICE) != 0) return
        val e = n.extras
        val newest = if (android.os.Build.VERSION.SDK_INT >= 30) e.getParcelableArray(Notification.EXTRA_MESSAGES)
            ?.let { Notification.MessagingStyle.Message.getMessagesFromBundleArray(it) }?.lastOrNull() else null
        val title = (e.getCharSequence(Notification.EXTRA_CONVERSATION_TITLE) ?: e.getCharSequence(Notification.EXTRA_TITLE) ?: "").toString()
        val text = (newest?.text ?: e.getCharSequence(Notification.EXTRA_BIG_TEXT) ?: e.getCharSequence(Notification.EXTRA_TEXT) ?: "").toString()
        if (title.isEmpty() && text.isEmpty()) return
        val item = Item(s.key, replyAction(n), n.contentIntent, s.packageName, label(s.packageName))
        shown[s.key] = item
        // This key may now mean something else, so any earlier match is void.
        routes.entries.removeAll { it.value.key == s.key }
        val j = { t: Long? ->
            buildJsonObject {
                put("t", "notif.posted"); put("key", s.key); put("pkg", s.packageName); put("app", item.app)
                put("title", title.take(200)); put("text", text.take(4000)); put("time", s.postTime)
                put("reply", item.reply != null); put("thread", t)
                // What the computer needs to sort the notification and link it to a chat or a call.
                put("category", n.category ?: ""); put("channel", n.channelId ?: "")
                put("number", number(e, newest)); put("open", item.open != null || packageManager.getLaunchIntentForPackage(s.packageName) != null)
            }
        }
        item.json = j(null)
        // The phone's own Notifications tab.
        val note = { t: Long? -> Notifs.Note(s.key, s.packageName, item.app, title.take(200), text.take(4000), s.postTime, n.category ?: "", n.channelId ?: "",
            number(e, newest), t, item.reply != null, item.open != null || packageManager.getLaunchIntentForPackage(s.packageName) != null) }
        NotifCenter.posted(note(null))
        handler.removeCallbacksAndMessages(s.key)
        if (s.packageName !in MESSAGING) return LinkService.post { item.json!! }
        // Texts: find their conversation. The database row can appear after the notification.
        val sender = (newest?.senderPerson?.name ?: e.getCharSequence(Notification.EXTRA_TITLE) ?: "").toString()
        val time = newest?.timestamp?.takeIf { it > 0 } ?: s.postTime
        fun attempt(i: Int) {
            if (shown[s.key] !== item) return
            val m = LinkService.messages(this)
            val t = try { Routes.match(text, time, sender, m.recentIncoming(), m::nameOf) } catch (x: SecurityException) { null }
            if (t == null && i < WAITS.size) { handler.postAtTime({ attempt(i + 1) }, s.key, android.os.SystemClock.uptimeMillis() + WAITS[i]); return }
            item.json = j(t)
            if (t != null) NotifCenter.posted(note(t))
            if (t != null && item.reply != null) routes[t] = Route(s.key, item.reply)
            LinkService.post { item.json!! }
            LinkService.post { routesJson() }
        }
        attempt(0)
    }

    private fun label(pkg: String) = try {
        packageManager.getApplicationLabel(packageManager.getApplicationInfo(pkg, 0)).toString()
    } catch (e: Exception) { pkg }

    fun markRead(key: String) = handler.post {
        val n = try { activeNotifications?.find { it.key == key }?.notification } catch (_: SecurityException) { null } ?: return@post
        val a = n.actions?.find { it.semanticAction == Notification.Action.SEMANTIC_ACTION_MARK_AS_READ } ?: return@post
        try { a.actionIntent.send() } catch (_: android.app.PendingIntent.CanceledException) {}
    }

    class Item(val key: String, val reply: Notification.Action?, val open: PendingIntent?, val pkg: String, val app: String) { @Volatile var json: JsonObject? = null }
    class Route(val key: String, val action: Notification.Action) { @Volatile var live = true }

    companion object {
        val MESSAGING = setOf("com.google.android.apps.messaging", "com.samsung.android.messaging")
        private val WAITS = longArrayOf(1000, 3000, 6000)
        @Volatile var instance: NotifService? = null
        val shown = ConcurrentHashMap<String, Item>()
        val routes = ConcurrentHashMap<Long, Route>()

        fun routesJson() = buildJsonObject {
            put("t", "routes")
            putJsonArray("threads") { routes.forEach { (t, r) -> addJsonObject { put("thread", t); put("live", r.live) } } }
        }
        /** The sender's phone number, when the app says who it is with a tel: address. */
        @Suppress("DEPRECATION")
        fun number(e: Bundle, newest: Notification.MessagingStyle.Message?): String {
            val people = listOfNotNull(newest?.senderPerson?.uri) + (e.getParcelableArrayList<android.app.Person>(Notification.EXTRA_PEOPLE_LIST)?.mapNotNull { it.uri } ?: emptyList())
            return people.firstOrNull { it.startsWith("tel:") }?.let { android.net.Uri.decode(it.removePrefix("tel:")) }?.take(40) ?: ""
        }
        fun replyAction(n: Notification): Notification.Action? =
            n.actions?.firstOrNull { a -> a.actionIntent != null && a.remoteInputs?.any { it.allowFreeFormInput } == true }

        fun reply(svc: android.content.Context, a: Notification.Action, text: String): Pair<String, String> {
            val inputs = a.remoteInputs
            val i = Intent()
            RemoteInput.addResultsToIntent(inputs, i, Bundle().apply { inputs.filter { it.allowFreeFormInput }.forEach { putCharSequence(it.resultKey, text) } })
            return try {
                a.actionIntent.send(svc, 0, i)
                "handed" to ""
            } catch (e: PendingIntent.CanceledException) {
                "failed" to "That reply is no longer available"
            }
        }
    }
}
