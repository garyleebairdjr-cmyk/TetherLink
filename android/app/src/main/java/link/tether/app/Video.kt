package link.tether.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Person
import android.content.Context
import android.content.Intent
import android.media.AudioAttributes
import android.media.RingtoneManager
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.telephony.PhoneStateListener
import android.telephony.TelephonyCallback
import android.telephony.TelephonyManager
import android.util.Log
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import kotlinx.serialization.json.*
import link.tether.protocol.*
import java.io.File
import java.net.Inet4Address
import java.net.NetworkInterface
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.concurrent.thread

/** Video-call contacts in the app's private files; never in the phone's own contacts or backups. */
class VideoStore(dir: File) : PeerStore {
    private val file = File(dir, "video_contacts.json")
    private val logFile = File(dir, "video_calls.json")
    @Synchronized private fun load(): List<PeerContact> = runCatching {
        Json.parseToJsonElement(file.readText()).jsonArray.map { it.jsonObject }.map {
            PeerContact(Crypto.unb64x32(it.str("fp")), VideoCrypto.unb64(it.str("cert")), it.str("name"), it.strings("addrs"),
                (it["verified"] as? JsonPrimitive)?.booleanOrNull == true, it.long("added"))
        }
    }.getOrDefault(emptyList())
    @Synchronized private fun save(l: List<PeerContact>) {
        val tmp = File(file.path + ".new")
        tmp.writeText(JsonArray(l.map { c -> buildJsonObject {
            put("fp", Crypto.b64(c.fp)); put("cert", Crypto.b64(c.cert)); put("name", c.name)
            put("addrs", JsonArray(c.addrs.map(::JsonPrimitive))); put("verified", c.verified); put("added", c.added)
        } }).toString())
        tmp.renameTo(file)
    }
    @Synchronized private fun change(fp: ByteArray, f: (PeerContact) -> PeerContact?) =
        save(load().mapNotNull { if (it.fp.contentEquals(fp)) f(it) else it })
    override fun contacts() = load()
    @Synchronized override fun add(cert: ByteArray, name: String, addrs: List<String>, now: Long) {
        val fp = Crypto.fingerprint(cert)
        val l = load()
        val old = l.firstOrNull { it.fp.contentEquals(fp) }
        save(l.filterNot { it.fp.contentEquals(fp) } + PeerContact(fp, cert, old?.name ?: name, addrs, old?.verified ?: false, old?.added ?: now))
    }
    override fun setAddrs(fp: ByteArray, addrs: List<String>) = change(fp) { it.copy(addrs = addrs) }
    override fun rename(fp: ByteArray, name: String) = change(fp) { it.copy(name = name) }
    override fun setVerified(fp: ByteArray, yes: Boolean) = change(fp) { it.copy(verified = yes) }
    override fun remove(fp: ByteArray) = change(fp) { null }
    @Synchronized override fun log(fp: ByteArray, start: Long, end: Long, dir: String, kind: String, result: String) {
        val old = runCatching { Json.parseToJsonElement(logFile.readText()).jsonArray.toList() }.getOrDefault(emptyList())
        val row = buildJsonObject { put("fp", Crypto.b64(fp)); put("start", start); put("end", end); put("dir", dir); put("kind", kind); put("result", result) }
        logFile.writeText(JsonArray((listOf<JsonElement>(row) + old).take(200)).toString())
    }
    fun calls(): List<JsonObject> = runCatching { Json.parseToJsonElement(logFile.readText()).jsonArray.map { it.jsonObject } }.getOrDefault(emptyList())
}

/** The current call, as the call screen shows it. */
data class VCall(
    val room: String, val fp: String, val name: String, val kind: String, val outgoing: Boolean,
    val phase: String, val words: String, val since: Long = 0, val path: String = "",
    val remoteCam: Boolean = true, val remoteMic: Boolean = true, val hold: Boolean = false,
    /** The other side's connection is too slow for pictures: their camera paused, sound continues. */
    val remoteSlow: Boolean = false,
    /** This phone's share: "off", "asking" (the system's consent sheet is open) or "on". */
    val share: String = "off",
    /** The other side's share: "none", "asking", "on", "cancelled", "off" or "paused". */
    val remoteShare: String = "none",
    /** What to say about the other side's share, and since when. */
    val shareNote: String = "", val noteAt: Long = 0,
    /** A group call (several legs, one per other person). */
    val group: Boolean = false,
    /** For a ring: the group call it invites to (its "conf" object). */
    val conf: JsonObject? = null,
)
/** One other person in a group call, as the tiles show them. */
data class GLeg(val room: String, val fp: String, val connected: Boolean = false, val cam: Boolean = true, val mic: Boolean = true,
                val share: String = "none", val shareNote: String = "", val noteAt: Long = 0, val slow: Boolean = false)
data class ChatLine(val from: String, val name: String, val text: String, val ts: Long, val mine: Boolean)

/** What the viewer says about the other side's share (the desktop says the same, desktop/src/share.js). */
fun shareWords(state: String, name: String) = when (state) {
    "asking" -> "$name is choosing what to share…"
    "cancelled" -> "$name cancelled sharing"
    "off" -> "$name stopped sharing"
    "paused" -> "$name stopped sharing for a phone call"
    else -> ""
}

/**
 * Video calls with other Tether Link installs: one listener for the whole app, the contact list,
 * pairing, and the call in progress. Calls can come in while Tether Link runs: when it is paired
 * with a computer (its connection service keeps running), or while the Video calls screen is open.
 */
object Video {
    private const val TAG = "TetherLink"
    const val CH_RING = "vcall-ring"
    const val CH_CALL = "vcall"
    const val NOTE_RING = 41
    @Volatile var peers: Peers? = null; private set
    lateinit var store: VideoStore; private set
    private lateinit var app: Context
    val contacts = mutableStateListOf<JsonObject>()
    val call = mutableStateOf<VCall?>(null)
    val incoming = mutableStateOf<VCall?>(null)
    val pairCode = mutableStateOf<Pair<String, String>?>(null)
    val message = mutableStateOf("")
    /** The group call this phone is in, as the protocol reports it (no keys). */
    val conf = mutableStateOf<JsonObject?>(null)
    /** Each other person's leg, by room. */
    val legs = androidx.compose.runtime.mutableStateMapOf<String, GLeg>()
    /** This call's chat; never written anywhere. */
    val chat = mutableStateListOf<ChatLine>()
    val unread = mutableStateOf(0)
    val hands = androidx.compose.runtime.mutableStateMapOf<String, Boolean>()
    /** Joining with a link: state and words. */
    val joining = mutableStateOf<Pair<String, String>?>(null)
    private val listeners = CopyOnWriteArrayList<(JsonObject) -> Unit>()
    private var nsdReg: NsdManager.RegistrationListener? = null
    @Volatile var listenError = ""

    @Synchronized fun start(c: Context) {
        if (peers != null) return
        app = c.applicationContext
        store = VideoStore(app.filesDir)
        val nm = app.getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel(CH_RING, "Incoming video calls", NotificationManager.IMPORTANCE_HIGH).apply {
            setSound(RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE),
                AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_NOTIFICATION_RINGTONE).setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build())
            vibrationPattern = longArrayOf(0, 600, 400, 600); enableVibration(true)
        })
        nm.createNotificationChannel(NotificationChannel(CH_CALL, "Video call in progress", NotificationManager.IMPORTANCE_LOW))
        val p = Peers(Keys.device(), { LinkService.deviceName(app) }, store, ::event, { Log.i(TAG, it) })
        // libwebrtc's FrameCryptor encrypts each frame end to end: calls through a group-call server work.
        p.sfuCapable = true
        peers = p
        NetVideo.load(app)
        VideoQuality.load(app)
        NetVideo.apply()
        refreshAddrs()
        thread(name = "tl-peer-start") {
            listenError = try { p.listen(DEFAULT_PEER_PORT); refreshAddrs(); "" } catch (e: Exception) {
                Log.w(TAG, "video: could not listen: ${e.message}"); "Port $DEFAULT_PEER_PORT is in use, so others cannot call this phone."
            }
        }
        refreshContacts()
    }
    fun listen(f: (JsonObject) -> Unit) { listeners.add(f) }
    fun unlisten(f: (JsonObject) -> Unit) { listeners.remove(f) }

    /** IPv4 addresses on Wi-Fi or Ethernet; cellular addresses are not reachable from home networks. */
    fun refreshAddrs() {
        val p = peers ?: return
        val port = p.port.takeIf { it != 0 } ?: DEFAULT_PEER_PORT
        p.addrs = runCatching {
            NetworkInterface.getNetworkInterfaces().toList().filter { it.isUp && !it.isLoopback && (it.name.startsWith("wlan") || it.name.startsWith("eth")) }
                .flatMap { it.inetAddresses.toList() }.filterIsInstance<Inet4Address>().filter { !it.isLinkLocalAddress }
                .map { "${it.hostAddress}:$port" }.take(6)
        }.getOrDefault(emptyList())
    }
    /**
     * The video contacts' names from the app's private file, so Calls and Contacts can offer
     * Video; nothing starts listening until a call or the Video tab.
     */
    fun preload(c: Context) {
        if (peers != null || contacts.isNotEmpty()) return
        val dir = c.applicationContext.filesDir
        thread(name = "tl-video-names") {
            val l = runCatching { VideoStore(dir).contacts() }.getOrDefault(emptyList())
                .map { buildJsonObject { put("fp", Crypto.b64(it.fp)); put("name", it.name) } }
            android.os.Handler(android.os.Looper.getMainLooper()).post { if (peers == null && contacts.isEmpty()) contacts.addAll(l.sortedBy { it.str("name").lowercase() }) }
        }
    }

    fun refreshContacts() {
        val l = peers?.contacts()?.map { it.jsonObject } ?: return
        android.os.Handler(android.os.Looper.getMainLooper()).post { contacts.clear(); contacts.addAll(l.sortedBy { it.str("name").lowercase() }) }
    }

    // ---- pairing ----
    fun openPairing(): String {
        refreshAddrs()
        val link = peers!!.openPairing()
        announce(true)
        return link
    }
    fun closePairing() { peers?.closePairing(); announce(false); pairCode.value = null }
    private fun announce(on: Boolean) {
        val m = app.getSystemService(NsdManager::class.java)
        nsdReg?.let { runCatching { m.unregisterService(it) } }
        nsdReg = null
        if (!on) return
        // A random name: nothing identifying is broadcast, and only while Add contact is open.
        val info = NsdServiceInfo().apply { serviceName = Crypto.b64(Crypto.random32()).take(10).lowercase().replace('-', 'x').replace('_', 'x'); serviceType = "_tetherlink-peer._tcp"; port = peers?.port ?: DEFAULT_PEER_PORT }
        val l = object : NsdManager.RegistrationListener {
            override fun onServiceRegistered(i: NsdServiceInfo) {}
            override fun onRegistrationFailed(i: NsdServiceInfo, e: Int) {}
            override fun onServiceUnregistered(i: NsdServiceInfo) {}
            override fun onUnregistrationFailed(i: NsdServiceInfo, e: Int) {}
        }
        runCatching { m.registerService(info, NsdManager.PROTOCOL_DNS_SD, l); nsdReg = l }
    }
    /** Installs nearby with Add contact open, for [ms]; calls [found] with each address and name. */
    fun nearby(ms: Long, found: (String, String) -> Unit) {
        val m = app.getSystemService(NsdManager::class.java)
        val mine = peers?.addrs.orEmpty()
        val seen = java.util.Collections.synchronizedSet(HashSet<String>())
        val l = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(t: String) {}
            override fun onDiscoveryStopped(t: String) {}
            override fun onStartDiscoveryFailed(t: String, e: Int) {}
            override fun onStopDiscoveryFailed(t: String, e: Int) {}
            override fun onServiceLost(i: NsdServiceInfo) {}
            @Suppress("DEPRECATION")
            override fun onServiceFound(i: NsdServiceInfo) = m.resolveService(i, object : NsdManager.ResolveListener {
                override fun onResolveFailed(i: NsdServiceInfo, e: Int) {}
                override fun onServiceResolved(r: NsdServiceInfo) {
                    val h = r.host as? Inet4Address ?: return
                    val a = "${h.hostAddress}:${r.port}"
                    if (a in mine || !seen.add(a)) return
                    thread { peers?.who(a)?.let { found(a, it) } }
                }
            })
        }
        runCatching { m.discoverServices("_tetherlink-peer._tcp", NsdManager.PROTOCOL_DNS_SD, l) }
        android.os.Handler(android.os.Looper.getMainLooper()).postDelayed({ runCatching { m.stopServiceDiscovery(l) } }, ms)
    }

    // ---- calls ----
    fun startCall(fp: String, name: String, kind: String, done: (String?) -> Unit) {
        val p = peers ?: return done("Video calls are not ready yet.")
        if (call.value != null) return done("You are already in a call.")
        call.value = VCall("", fp, name, kind, true, "connecting", "Connecting…")
        watchPhone(true)
        thread {
            try { val room = p.call(Crypto.unb64x32(fp), kind); call.value = call.value?.copy(room = room); done(null) }
            catch (e: Exception) { call.value = null; done(e.message ?: "Could not call") }
        }
    }
    fun accept(audioOnly: Boolean): Boolean {
        val i = incoming.value ?: return false
        stopRinging()
        incoming.value = null
        call.value = i.copy(phase = "answering", words = "Connecting…", kind = if (audioOnly) "audio" else i.kind, outgoing = false,
            group = i.conf != null, name = if (i.conf != null) "Group call" else i.name)
        watchPhone(true)
        thread { if (peers?.accept(i.room, audioOnly) != true) { call.value = null; say("The call is no longer there.") } }
        return true
    }
    fun decline() {
        val i = incoming.value ?: return
        stopRinging(); incoming.value = null
        thread { peers?.decline(i.room) }
    }
    fun hangUp() {
        val c = call.value
        call.value = null
        consent = null
        watchPhone(false)
        CallEngine.stop()
        val group = c?.group == true || conf.value != null
        clearGroup()
        if (group) thread { peers?.confLeave() }
        else if (c != null && c.room.isNotEmpty()) thread { peers?.hangup(c.room) }
    }
    private fun clearGroup() { conf.value = null; legs.clear(); chat.clear(); unread.value = 0; hands.clear() }
    fun say(m: String) { message.value = m }
    fun phoneCall(state: String) {
        // A phone call makes new video calls hear "busy", and holds the one in progress.
        peers?.busyElsewhere = state == "ringing" || state == "active"
        // The phone's own call screen (with the caller's number) must never be shared.
        if ((state == "ringing" || state == "active") && call.value?.share != "off")
            stopShare("paused", "Screen sharing stopped for the phone call, so its screen is not shared. Share again after the call.")
        val c = call.value ?: return
        val hold = state == "active"
        if (c.hold != hold) {
            call.value = c.copy(hold = hold, words = if (hold) "On hold during a phone call" else NetVideo.pathWords(c.path.ifEmpty { null }))
            CallEngine.hold(hold)
        }
    }

    private fun event(e: JsonObject) {
        if (groupEvent(e)) { listeners.forEach { it(e) }; return }
        val c = call.value
        val mine = c != null && !c.group && (c.room.isEmpty() || c.room == e.str("room"))
        when (e.type) {
            "vcontacts" -> refreshContacts()
            "vpair.code" -> pairCode.value = e.str("name") to e.str("code")
            "vpair.done" -> { pairCode.value = null; say("${e.str("name")} is now a contact."); refreshContacts() }
            "vpair.ended" -> { pairCode.value = null; say("Pairing did not finish.") }
            "vcall.progress" -> if (mine) call.value = c!!.copy(room = e.str("room"), phase = e.str("state"), words = if (e.str("state") == "ringing") "Ringing…" else "Connecting…")
            "vcall.incoming" -> if (call.value == null && incoming.value == null) {
                incoming.value = VCall(e.str("room"), e.str("fp"), e.str("name"), e.str("kind"), false, "ringing", "Incoming call", conf = e["conf"] as? JsonObject)
                ring(incoming.value!!)
            }
            "vcall.accepted" -> if (mine) {
                call.value = c!!.copy(phase = "answering", words = "Connecting…", remoteCam = (e["audioOnly"] as? JsonPrimitive)?.booleanOrNull != true && c.kind == "video")
                CallEngine.offer(app, call.value!!)
            }
            "vcall.offer" -> if (mine) CallEngine.answer(app, c!!, e.str("sdp"))
            "vcall.answer" -> if (mine) CallEngine.remoteAnswer(e.str("sdp"), e.str("room"))
            "vcall.share" -> if (mine) {
                val st = e.str("state")
                call.value = c!!.copy(remoteShare = st, shareNote = shareWords(st, c.name), noteAt = System.currentTimeMillis())
            }
            "vcall.state" -> if (mine) call.value = c!!.copy(remoteCam = (e["camera"] as? JsonPrimitive)?.booleanOrNull != false, remoteMic = (e["mic"] as? JsonPrimitive)?.booleanOrNull != false,
                remoteSlow = (e["slow"] as? JsonPrimitive)?.booleanOrNull == true)
            "vcall.ended" -> {
                if (incoming.value?.room == e.str("room")) { stopRinging(); incoming.value = null; missed(e) }
                if (mine) { consent = null; watchPhone(false); CallEngine.stop(); call.value = null; say(e.str("words")) }
                app.stopService(Intent(app, VideoCallService::class.java))
            }
        }
        listeners.forEach { it(e) }
    }
    /** The engine says media flows on a leg. */
    fun legUp(room: String, path: String?) {
        val l = legs[room]
        if (l != null) {
            legs[room] = l.copy(connected = true)
            val c = call.value ?: return
            if (c.phase != "connected") call.value = c.copy(phase = "connected", words = "Connected", since = System.currentTimeMillis())
            thread { peers?.mediaUp(room); peers?.sendExtra(room, buildJsonObject { put("t", "video.state"); put("camera", CallEngine.camOn); put("mic", CallEngine.micOn) }) }
            return
        }
        connected(path)
    }
    /** A leg could not connect or lost its connection: in a group call only that person goes. */
    fun legFailed(room: String, words: String) {
        if (legs.containsKey(room) || call.value?.group == true) { CallEngine.stopLeg(room); thread { peers?.hangup(room) }; return }
        say(words); hangUp()
    }
    /** The engine says media flows. */
    fun connected(path: String?) {
        val c = call.value ?: return
        val w = NetVideo.pathWords(path)
        if (c.phase != "connected") { call.value = c.copy(phase = "connected", words = w, since = System.currentTimeMillis(), path = path ?: ""); thread { peers?.mediaUp(c.room) } }
        else if (path != null && path != c.path) call.value = c.copy(words = w, path = path)
    }
    fun reconnecting(yes: Boolean) { call.value?.let { call.value = it.copy(words = if (yes) "Reconnecting…" else NetVideo.pathWords(it.path.ifEmpty { null })) } }
    // ---- the phone's own calls during a video call ----
    // LinkService reports phone calls only while paired with a computer; a video call watches by
    // itself too (when allowed to read the phone's state), so a ringing call always stops a share.
    private var phoneWatch: Any? = null
    @Suppress("DEPRECATION")
    @Synchronized private fun watchPhone(on: Boolean) {
        val tm = app.getSystemService(TelephonyManager::class.java) ?: return
        phoneWatch?.let { w ->
            runCatching { if (Build.VERSION.SDK_INT >= 31 && w is TelephonyCallback) tm.unregisterTelephonyCallback(w) else if (w is PhoneStateListener) tm.listen(w, PhoneStateListener.LISTEN_NONE) }
        }
        phoneWatch = null
        if (!on || app.checkSelfPermission(android.Manifest.permission.READ_PHONE_STATE) != android.content.pm.PackageManager.PERMISSION_GRANTED) return
        fun state(s: Int) = phoneCall(when (s) { TelephonyManager.CALL_STATE_RINGING -> "ringing"; TelephonyManager.CALL_STATE_OFFHOOK -> "active"; else -> "idle" })
        runCatching {
            if (Build.VERSION.SDK_INT >= 31) {
                val cb = object : TelephonyCallback(), TelephonyCallback.CallStateListener { override fun onCallStateChanged(s: Int) = state(s) }
                tm.registerTelephonyCallback(app.mainExecutor, cb); phoneWatch = cb
            } else {
                val l = object : PhoneStateListener() { override fun onCallStateChanged(s: Int, n: String?) = state(s) }
                tm.listen(l, PhoneStateListener.LISTEN_CALL_STATE); phoneWatch = l
            }
        }
    }

    // ---- sharing this phone's screen ----
    /** The system's consent, held only until the service has started as a media-projection service. */
    @Volatile var consent: Intent? = null; private set
    const val SHARE_FPS = 15
    private fun sendShare(state: String) = sendAll(buildJsonObject { put("t", "video.share"); put("state", state) })
    /** To every leg in a group call, or the one call. */
    private fun sendAll(body: JsonObject) {
        val c = call.value ?: return
        thread { if (c.group) peers?.sendExtraAll(body) else peers?.sendExtra(c.room, body) }
    }
    /** Share was pressed: the consent sheet opens now. */
    fun askShare() {
        val c = call.value ?: return
        if (c.share != "off") return
        call.value = c.copy(share = "asking")
        sendShare("asking")
    }
    /** The consent sheet's answer. Nothing is captured without it. */
    fun shareConsent(data: Intent?) {
        val c = call.value ?: return
        if (data == null) {
            call.value = c.copy(share = "off")
            sendShare("cancelled")
            say("Screen sharing was cancelled. Nothing was shared.")
            return
        }
        consent = data
        // The service first becomes a media-projection service, then starts the capture.
        app.startForegroundService(Intent(app, VideoCallService::class.java).setAction(VideoCallService.SHARE))
    }
    /** Called by the service once it may project: start capturing. */
    fun beginShare(c: Context) {
        val data = consent ?: return
        consent = null
        CallEngine.startShare(c, data, SHARE_FPS) { ok ->
            val now = call.value ?: return@startShare
            if (ok) { call.value = now.copy(share = "on"); sendShare("on") }
            else { call.value = now.copy(share = "off"); sendShare("cancelled"); say("Screen sharing could not start.") }
            refreshService()
        }
    }
    /** Stop sharing (the call screen, the notification, the system, or a phone call). */
    fun stopShare(state: String = "off", words: String = "") {
        val c = call.value
        consent = null
        CallEngine.stopShare(app)
        if (c != null && c.share != "off") {
            call.value = c.copy(share = "off")
            sendShare(state)
            if (words.isNotEmpty()) say(words)
        }
        refreshService()
    }
    /** The call's notification and service types follow whether we share. */
    private fun refreshService() {
        if (call.value != null) runCatching { app.startForegroundService(Intent(app, VideoCallService::class.java)) }
    }
    private var lastCam = true
    private var lastMic = true
    @Volatile private var slowNow = false
    /** Camera and microphone as set here; the camera counts as off while the connection is too slow. */
    fun sendState(cam: Boolean, mic: Boolean) {
        lastCam = cam; lastMic = mic
        sendAll(buildJsonObject { put("t", "video.state"); put("camera", cam && !slowNow); put("mic", mic); put("slow", slowNow) })
    }
    /** The connection became too slow for pictures (or has room again): say so here and there. */
    fun slow(on: Boolean) = main {
        if (slowNow == on) return@main
        slowNow = on
        if (call.value == null) return@main
        if (CallEngine.camOn) say(if (on) "Your camera is paused: the connection is too slow for pictures. Sound continues." else "Your camera is back on.")
        thread { runCatching { sendState(lastCam, lastMic) } }
    }

    // ---- Call details (shown only when asked for; nothing is stored) ----
    val details = androidx.compose.runtime.mutableStateMapOf<String, link.tether.protocol.CallDetails.Snapshot>()
    fun details(room: String, s: link.tether.protocol.CallDetails.Snapshot) = main { if (call.value != null) details[room] = s }
    fun dropDetails(room: String) = main { details.remove(room) }
    fun clearDetails() = main { details.clear(); slowNow = false; lastCam = true; lastMic = true }

    // ---- group calls ----
    private fun main(f: () -> Unit) = android.os.Handler(android.os.Looper.getMainLooper()).post(f)
    private fun bg(f: () -> Unit) = thread { try { f() } catch (e: Exception) { say(e.message ?: "That did not work.") } }
    fun nameOf(fp: String): String = (conf.value?.get("members") as? JsonArray)?.map { it.jsonObject }?.firstOrNull { it.str("fp") == fp }?.str("name")
        ?: contacts.firstOrNull { it.str("fp") == fp }?.str("name") ?: "Someone"
    fun members(): List<JsonObject> = (conf.value?.get("members") as? JsonArray)?.map { it.jsonObject } ?: emptyList()
    fun waiting(): List<JsonObject> = (conf.value?.get("waiting") as? JsonArray)?.map { it.jsonObject } ?: emptyList()
    fun isHost() = (conf.value?.get("isHost") as? JsonPrimitive)?.booleanOrNull == true
    fun startGroup(fromRoom: String? = null) = bg { peers?.confStart(fromRoom); watchPhone(true) }
    fun invite(fp: String) = bg { peers?.confInvite(Crypto.unb64x32(fp)) }
    fun inviteLink(minutes: Int, done: (String?) -> Unit) = thread { val l = runCatching { peers?.confLink(minutes) }.getOrElse { say(it.message ?: ""); null }; main { done(l) } }
    fun revokeLinks() = bg { peers?.confRevoke(null) }
    fun admit(fp: String, yes: Boolean) = bg { if (yes) peers?.confAdmit(Crypto.unb64x32(fp)) else peers?.confRefuse(Crypto.unb64x32(fp)) }
    fun removeMember(fp: String) = bg { peers?.confRemove(Crypto.unb64x32(fp)) }
    fun lockRoom(on: Boolean) = bg { peers?.confLock(on) }
    fun waitingRoom(on: Boolean) = bg { peers?.confWaitingRoom(on) }
    fun muteAll() = bg { peers?.confMuteAll(); say("Everyone was asked to mute. They can unmute themselves.") }
    fun endForAll() { bg { peers?.confEnd() }; CallEngine.stop(); call.value = null; clearGroup(); watchPhone(false) }
    fun sendChat(text: String) {
        val t = text.trim()
        if (t.isEmpty()) return
        chat.add(ChatLine(conf.value?.str("me") ?: "", "You", t, System.currentTimeMillis(), true))
        bg { peers?.chat(t) }
    }
    fun raiseHand(up: Boolean) { conf.value?.str("me")?.let { hands[it] = up }; bg { peers?.confHand(up) } }
    fun joinWithLink(link: String, name: String) {
        joining.value = "knocking" to "Reaching the host…"
        thread {
            try { peers?.confJoin(link.trim(), name) } catch (e: Exception) { joining.value = "refused" to (e.message ?: "The link did not work.") }
        }
    }
    /** Pause drawing (and ask to stop sending) the camera of someone whose tile is off screen. */
    fun viewCam(room: String, on: Boolean) {
        CallEngine.viewCam(room, on)
        thread { peers?.sendExtra(room, buildJsonObject { put("t", "video.view"); put("cam", on) }) }
    }
    private fun applyConf(st: JsonObject?) {
        if (st == null) { if (call.value?.group == true) { CallEngine.stop(); call.value = null; watchPhone(false) }; clearGroup(); return }
        conf.value = st
        joining.value = null
        val ls = (st["legs"] as? JsonObject)?.mapValues { it.value.jsonPrimitive.content } ?: emptyMap()
        for ((fp, room) in ls) if (!legs.containsKey(room)) {
            val c = call.value
            // A two-person call that became a group call keeps its leg.
            legs[room] = if (c != null && !c.group && c.room == room) GLeg(room, fp, c.phase == "connected", c.remoteCam, c.remoteMic) else GLeg(room, fp)
        }
        for (r in legs.keys.toList()) if (r !in ls.values) { legs.remove(r); CallEngine.stopLeg(r) }
        val c = call.value
        if (c == null) call.value = VCall("", "", "Group call", "video", true, "connecting", "Connecting…", group = true)
        else if (!c.group) call.value = c.copy(group = true, name = "Group call")
        if (st.str("mode") == "sfu") viaServer(st)
    }
    /** Through a group-call server: join it once the host's token is here, then keep the key and seats current. */
    private var sfuTried = 0L
    private fun viaServer(st: JsonObject) {
        val p = peers ?: return
        val ready = (st["sfuReady"] as? JsonPrimitive)?.booleanOrNull == true
        val up = (st["sfuUp"] as? JsonPrimitive)?.booleanOrNull == true
        val key = p.sfuFrameKey()
        if (ready && !up && key != null && !CallEngine.sfuRunning() && System.currentTimeMillis() - sfuTried > 5000) {
            sfuTried = System.currentTimeMillis()
            val c = call.value ?: return
            CallEngine.sfuStart(app, c, key, { offer -> p.sfuJoin(offer) }) { why -> main { say(why) } }
        }
        key?.let { CallEngine.sfuKey(it) }
        val seats = (st["seats"] as? JsonObject)?.mapNotNull { (f, n) -> (n as? JsonPrimitive)?.intOrNull?.let { f to it } }?.toMap().orEmpty()
        CallEngine.sfuSeats(seats)
    }
    /** Events of a group call; true when handled. */
    private fun groupEvent(e: JsonObject): Boolean {
        val room = e.str("room")
        when (e.type) {
            "vconf" -> { val st = e["state"] as? JsonObject; main { applyConf(st) }; return true }
            "vconf.ended" -> { main { if (call.value?.group == true || conf.value != null) { CallEngine.stop(); call.value = null; clearGroup(); watchPhone(false) }; say(e.str("words")) }; return true }
            "vconf.chat" -> { main { chat.add(ChatLine(e.str("from"), e.str("name"), e.str("text"), e.long("ts"), false)); unread.value++ }; return true }
            "vconf.hand" -> { main { hands[e.str("from")] = (e["up"] as? JsonPrimitive)?.booleanOrNull == true }; return true }
            "vconf.muteall" -> { CallEngine.mute(true); main { say(e.str("words")) }; return true }
            "vconf.knock" -> { say("${e.str("name")} is waiting to join. Open People to let them in."); return true }
            "vconf.note" -> { say(e.str("words")); return true }
            "vconf.join" -> { main { if (joining.value != null || e.str("state") != "cancelled") joining.value = e.str("state") to e.str("words") }; return true }
        }
        if (e.type == "vcall.incoming" || room.isEmpty()) return false
        val isLeg = legs.containsKey(room) || e.str("conf").isNotEmpty() || peers?.isConfLeg(room) == true
        // A two-person call stays a two-person call until the room arrives.
        if (!isLeg || (call.value?.group != true && conf.value == null && !legs.containsKey(room) && e.type != "vcall.ended")) return false
        // The room's state may still be on its way to the screen: the call exists already.
        val c = call.value ?: if (e.type == "vcall.ended") return true else VCall("", "", "Group call", "video", true, "connecting", "Connecting…", group = true).also { call.value = it; watchPhone(true) }
        when (e.type) {
            "vcall.accepted" -> CallEngine.offer(app, c, room)
            "vcall.offer" -> CallEngine.answer(app, c, e.str("sdp"), room)
            "vcall.answer" -> CallEngine.remoteAnswer(e.str("sdp"), room)
            "vcall.state" -> main { legs[room]?.let { legs[room] = it.copy(cam = (e["camera"] as? JsonPrimitive)?.booleanOrNull != false, mic = (e["mic"] as? JsonPrimitive)?.booleanOrNull != false,
                slow = (e["slow"] as? JsonPrimitive)?.booleanOrNull == true) } }
            "vcall.share" -> main { legs[room]?.let { val st = e.str("state"); legs[room] = it.copy(share = st, shareNote = shareWords(st, nameOf(it.fp)), noteAt = System.currentTimeMillis()) } }
            "vcall.view" -> CallEngine.sendCam(room, (e["cam"] as? JsonPrimitive)?.booleanOrNull != false)
            "vcall.ended" -> { CallEngine.stopLeg(room); main { legs.remove(room) } }
        }
        return true
    }

    // ---- ringing: a full-screen notification over the lock screen ----
    private fun ring(i: VCall) {
        val open = PendingIntent.getActivity(app, 10, Intent(app, VideoCallActivity::class.java), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val answer = PendingIntent.getActivity(app, 11, Intent(app, VideoCallActivity::class.java).setAction(VideoCallActivity.ANSWER), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val decline = PendingIntent.getBroadcast(app, 12, Intent(app, VideoCallReceiver::class.java).setAction(VideoCallReceiver.DECLINE), PendingIntent.FLAG_IMMUTABLE)
        val who = Person.Builder().setName(i.name).setImportant(true).build()
        val b = Notification.Builder(app, CH_RING).setSmallIcon(R.drawable.ic_link)
            .setContentTitle(i.name).setContentText(if (i.kind == "audio") "Audio call · Tether Link" else "Video call · Tether Link")
            .setCategory(Notification.CATEGORY_CALL).setOngoing(true).setFullScreenIntent(open, true).setContentIntent(open)
        if (Build.VERSION.SDK_INT >= 31) b.setStyle(Notification.CallStyle.forIncomingCall(who, decline, answer))
        else b.addAction(Notification.Action.Builder(null, "Decline", decline).build()).addAction(Notification.Action.Builder(null, "Answer", answer).build())
        runCatching { app.getSystemService(NotificationManager::class.java).notify(NOTE_RING, b.build()) }
    }
    fun stopRinging() = app.getSystemService(NotificationManager::class.java).cancel(NOTE_RING)
    private fun missed(e: JsonObject) {
        val n = Notification.Builder(app, CH_CALL).setSmallIcon(R.drawable.ic_link).setContentTitle("Missed call")
            .setContentText(contacts.firstOrNull { it.str("fp") == e.str("fp") }?.str("name") ?: "A Tether Link contact")
            .setContentIntent(PendingIntent.getActivity(app, 13, Intent(app, VideoActivity::class.java), PendingIntent.FLAG_IMMUTABLE)).setAutoCancel(true).build()
        runCatching { app.getSystemService(NotificationManager::class.java).notify(NOTE_RING + 1, n) }
    }
}
