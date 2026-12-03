package link.tether.app

import android.Manifest
import android.annotation.SuppressLint
import android.app.*
import android.bluetooth.BluetoothClass
import android.bluetooth.BluetoothManager
import android.content.*
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.database.ContentObserver
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.Uri
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.*
import android.telecom.TelecomManager
import android.telephony.TelephonyManager
import androidx.core.content.ContextCompat
import kotlinx.serialization.json.*
import link.tether.protocol.*
import java.net.InetSocketAddress
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

class LinkService : Service() {
    private lateinit var prefs: Prefs
    private val wake = LinkedBlockingQueue<Unit>(1)
    @Volatile private var running = true
    private val handler = Handler(Looper.getMainLooper())
    private var nsd: NsdManager.DiscoveryListener? = null
    private val found = ConcurrentHashMap<String, Pair<String, Int>>()
    private lateinit var backend: Backend

    override fun onBind(i: Intent?) = null

    override fun onCreate() {
        prefs = Prefs(this)
        backend = Backend(this)
        runCatching { Video.start(this) }
        backend.watchSpeaker(true)
        LinkService.running = this
        getSystemService(NotificationManager::class.java)
            .createNotificationChannel(NotificationChannel("link", "Connection", NotificationManager.IMPORTANCE_LOW))
        foreground("Looking for your computer")
        contentResolver.registerContentObserver(Uri.parse("content://mms-sms/"), true, observer)
        contentResolver.registerContentObserver(android.provider.ContactsContract.AUTHORITY_URI, true, people)
        ContextCompat.registerReceiver(this, callReceiver, IntentFilter(TelephonyManager.ACTION_PHONE_STATE_CHANGED), ContextCompat.RECEIVER_EXPORTED)
        val req = NetworkRequest.Builder().addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
            .removeCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET).build()
        getSystemService(ConnectivityManager::class.java).registerNetworkCallback(req, network)
        discover()
        thread(name = "link") { connectLoop() }
    }

    override fun onStartCommand(i: Intent?, f: Int, id: Int): Int {
        if (prefs.fingerprint == null) { stopSelf(); return START_NOT_STICKY }
        if (i?.action == QUIT) { stopForeground(STOP_FOREGROUND_REMOVE); stopSelf(); return START_NOT_STICKY }
        wake.offer(Unit)
        return START_STICKY
    }

    override fun onDestroy() {
        running = false
        session?.let { s -> thread { s.close() } }
        wake.offer(Unit)
        contentResolver.unregisterContentObserver(observer)
        contentResolver.unregisterContentObserver(people)
        unregisterReceiver(callReceiver)
        backend.watchSpeaker(false)
        if (LinkService.running === this) LinkService.running = null
        getSystemService(ConnectivityManager::class.java).unregisterNetworkCallback(network)
        nsd?.let { try { getSystemService(NsdManager::class.java).stopServiceDiscovery(it) } catch (_: Exception) {} }
        state = "Stopped"
    }

    private fun foreground(text: String) {
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        // Stops Tether Link on the phone until it is opened again, or the phone restarts.
        val quit = PendingIntent.getService(this, 1, Intent(this, LinkService::class.java).setAction(QUIT), PendingIntent.FLAG_IMMUTABLE)
        val n = Notification.Builder(this, "link").setSmallIcon(R.drawable.ic_link).setContentTitle(text)
            .setStyle(Notification.BigTextStyle().bigText(text)).setContentIntent(open).setOngoing(true)
            .addAction(Notification.Action.Builder(null, "Quit", quit).build()).build()
        startForeground(1, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        state = text
    }

    // ---- what to announce ----
    private val push = Runnable { session?.session?.changed() }
    private val peopleChanged = Runnable {
        messages(this).forgetNames()
        post { buildJsonObject { put("t", "contacts.changed") } }
    }
    private val people = object : ContentObserver(handler) {
        override fun onChange(self: Boolean, uri: Uri?) {
            handler.removeCallbacks(peopleChanged)
            handler.postDelayed(peopleChanged, 1500)
        }
    }
    private val observer = object : ContentObserver(handler) {
        override fun onChange(self: Boolean, uri: Uri?) {
            // Several notifications arrive per message; wait for the parts to be written.
            handler.removeCallbacks(push)
            handler.postDelayed(push, 700)
        }
    }

    @Volatile private var callState = buildJsonObject { put("t", "call"); put("state", "idle") }
    private val callReceiver = object : BroadcastReceiver() {
        @Suppress("DEPRECATION")
        override fun onReceive(c: Context, i: Intent) {
            val s = when (i.getStringExtra(TelephonyManager.EXTRA_STATE)) {
                TelephonyManager.EXTRA_STATE_RINGING -> "ringing"
                TelephonyManager.EXTRA_STATE_OFFHOOK -> "active"
                else -> "idle"
            }
            // Sent twice, once without the number; keep the number across both and into "active".
            val num = i.getStringExtra(TelephonyManager.EXTRA_INCOMING_NUMBER) ?: if (s == "idle") "" else callState.str("number")
            if (s != "ringing") backend.unmute()
            if (s == "idle") backend.releaseSpeaker()
            callState = buildJsonObject {
                put("t", "call"); put("state", s); put("number", num)
                put("name", if (num.isEmpty()) "" else messages(c).nameOf(num) ?: "")
                // Whether the computer can move the audio: needs "Manage ongoing calls".
                put("controls", inCallAllowed(c))
                if (s == "active") backend.liveFields().forEach { (k, v) -> put(k, v) }
            }
            android.util.Log.i("TetherLink", "call: phone state $s")
            Video.phoneCall(s)
            val now = callState
            post { now }
        }
    }
    fun call() = callState

    /** Tells the computer about speaker, mute, hold and so on, wherever they were changed. */
    fun callChanged() = handler.post {
        if (callState.str("state") != "active") return@post
        val now = JsonObject(callState - "ctl" + backend.liveFields())
        if (now == callState) return@post
        callState = now
        post { now }
    }

    // ---- finding and reaching the computer ----
    private val network = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(n: Network) {
            // Wi-Fi is back: prefer it over Bluetooth.
            session?.let { s -> if (s.bluetooth) thread { s.close() } }
            Video.refreshAddrs()
            wake.offer(Unit)
        }
    }

    private fun discover() {
        val m = getSystemService(NsdManager::class.java)
        val l = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(t: String) {}
            override fun onDiscoveryStopped(t: String) {}
            override fun onStartDiscoveryFailed(t: String, e: Int) {}
            override fun onStopDiscoveryFailed(t: String, e: Int) {}
            override fun onServiceLost(i: NsdServiceInfo) { found.remove(i.serviceName) }
            @Suppress("DEPRECATION")
            override fun onServiceFound(i: NsdServiceInfo) = m.resolveService(i, object : NsdManager.ResolveListener {
                override fun onResolveFailed(i: NsdServiceInfo, e: Int) {}
                override fun onServiceResolved(i: NsdServiceInfo) {
                    val h = i.host?.hostAddress ?: return
                    found[i.serviceName] = h to i.port
                    wake.offer(Unit)
                }
            })
        }
        nsd = l
        try { m.discoverServices("_tetherlink._tcp", NsdManager.PROTOCOL_DNS_SD, l) } catch (_: Exception) { nsd = null }
    }

    private fun connectLoop() {
        var wait = 2L
        while (running) {
            val fp = prefs.fingerprint ?: break
            val started = SystemClock.elapsedRealtime()
            var connected = false
            var why = ""
            try {
                val tls = open(fp)
                if (tls != null) {
                    val s = Session(tls.first, deviceName(this), backend, prefs.ledger)
                    session = Active(s, tls.first, tls.second)
                    // Only claims a connection once the computer has accepted us.
                    s.loop { connected = true; foreground("Connected to ${prefs.name}" + if (tls.second) " (Bluetooth)" else "") }
                    if (s.unpaired) { prefs.unpair(); foreground("Unpaired"); stopSelf(); return }
                } else {
                    val (wifi, bt) = radios()
                    why = Reach.explain(prefs.name, failures, wifi, bt)
                }
            } catch (e: Exception) {
                android.util.Log.i("TetherLink", "connection ended: ${e.javaClass.simpleName}")
            }
            session = null
            if (!running) return
            foreground(why.ifEmpty { if (connected) "Lost the connection to ${prefs.name}. Reconnecting…" else "Looking for ${prefs.name}" })
            if (SystemClock.elapsedRealtime() - started > 30_000) wait = 2
            if (wake.poll(wait, TimeUnit.SECONDS) != null) wait = 2 else wait = minOf(wait * 2, 120)
            Thread.sleep(300)
        }
    }

    fun knowBluetooth(a: String) { prefs.bluetooth = a }
    fun knownBluetooth(): String? = prefs.bluetooth

    /** The computer is about to use other addresses, for example after a port change. */
    fun moved(addresses: List<Pair<String, Int>>) { prefs.addresses = addresses + prefs.addresses }

    private val failures = ArrayList<Throwable>()

    /** Whether this phone is on Wi-Fi, and whether Bluetooth is on and allowed. */
    @SuppressLint("MissingPermission")
    private fun radios(): Pair<Boolean, Boolean> {
        val cm = getSystemService(ConnectivityManager::class.java)
        @Suppress("DEPRECATION")
        val wifi = cm.allNetworks.any { cm.getNetworkCapabilities(it)?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true }
        val allowed = Build.VERSION.SDK_INT < 31 || checkSelfPermission(Manifest.permission.BLUETOOTH_CONNECT) == PackageManager.PERMISSION_GRANTED
        val bt = allowed && getSystemService(BluetoothManager::class.java)?.adapter?.takeIf { it.isEnabled }?.bondedDevices
            .orEmpty().any { it.bluetoothClass?.majorDeviceClass == BluetoothClass.Device.Major.COMPUTER }
        return wifi to bt
    }

    /** First address that proves to be the paired computer. The Boolean is true for Bluetooth. */
    private fun open(fp: ByteArray): Pair<TlsStream, Boolean>? {
        val key = Keys.device()
        failures.clear()
        for (a in (found.values.toList() + prefs.addresses).distinct()) {
            try {
                val t = dial(a, key, fp)
                prefs.addresses = listOf(a) + prefs.addresses
                return t to false
            } catch (e: Exception) { failures += e }
        }
        return bluetooth(key, fp)?.let { it to true }
    }

    @SuppressLint("MissingPermission")
    private fun bluetooth(key: DeviceKey, fp: ByteArray): TlsStream? {
        if (Build.VERSION.SDK_INT >= 31 && checkSelfPermission(Manifest.permission.BLUETOOTH_CONNECT) != PackageManager.PERMISSION_GRANTED) return null
        val ad = getSystemService(BluetoothManager::class.java)?.adapter?.takeIf { it.isEnabled } ?: return null
        for (d in ad.bondedDevices.orEmpty()) {
            if (d.bluetoothClass?.majorDeviceClass != BluetoothClass.Device.Major.COMPUTER) continue
            try { return Bt.dial(d, key, fp).also { prefs.bluetooth = d.address } } catch (e: Exception) { failures += e }
        }
        return null
    }

    class Active(val session: Session, private val tls: TlsStream, val bluetooth: Boolean) { fun close() = tls.close() }

    companion object {
        const val QUIT = "link.tether.app.QUIT"
        val BT_UUID: UUID = UUID.fromString("6b1f6f2e-7c0d-4f5e-9d0a-546574684c6b")
        @Volatile var session: Active? = null
        @Volatile var running: LinkService? = null
        @Volatile var state = "Stopped"
        private var repo: Messages? = null
        @Synchronized fun messages(c: Context) = repo ?: Messages(c.applicationContext).also { repo = it }

        fun post(v: () -> JsonObject) { session?.session?.post(v) }
        fun start(c: Context) {
            if (Prefs(c).fingerprint != null) c.startForegroundService(Intent(c, LinkService::class.java))
        }
        fun deviceName(c: Context) = android.provider.Settings.Global.getString(c.contentResolver, "device_name") ?: Build.MODEL

        fun dial(a: Pair<String, Int>, key: DeviceKey, pin: ByteArray?): TlsStream {
            val s = java.net.Socket()
            try {
                s.connect(InetSocketAddress(a.first, a.second), 4000)
                s.soTimeout = 15_000 // for the handshake
                s.tcpNoDelay = true
                val t = TlsStream(s.getInputStream(), s.getOutputStream(), key, pin)
                t.handshake()
                // The computer pings every 20 s, and code pairing waits at most two minutes.
                s.soTimeout = 130_000
                return t
            } catch (e: Exception) {
                s.close(); throw e
            }
        }
    }
}

class Backend(private val c: LinkService) : PhoneBackend {
    private val m = LinkService.messages(c)
    private val sender = Sender(c)
    private val audio = c.getSystemService(AudioManager::class.java)
    @Volatile private var muted = false

    override fun batch(sms: Long, mms: Long, epoch: String) = m.batch(sms, mms, epoch)
    override fun threads() = m.threads()
    override fun page(thread: Long, before: Long, limit: Int) = m.page(thread, before, limit)
    override fun part(id: Long, chunk: (ByteArray, Boolean) -> Unit) = m.part(id, chunk)

    override fun send(cid: String, thread: Long, addresses: List<String>, text: String, mode: String): Pair<String, String> {
        if (text.isBlank() || text.length > 5000) return "failed" to "Message is empty or too long"
        if (mode == "reply") {
            // Never falls back to SMS on its own: the user chose how this is sent.
            val r = NotifService.routes[thread] ?: return "failed" to "No Google Messages reply is available for this chat"
            return NotifService.reply(c, r.action, text)
        }
        // The thread's own recipients are authoritative; the computer's list is only for new chats.
        val to = if (thread > 0) m.addresses(thread) else addresses
        return sender.send(to, text)
    }
    override fun notifReply(key: String, text: String): Pair<String, String> {
        val a = NotifService.shown[key]?.reply ?: return "failed" to "That notification is gone"
        return NotifService.reply(c, a, text)
    }
    override fun notifDismiss(key: String) { NotifService.instance?.cancelNotification(key) }
    override fun notifDismissAll() { NotifService.instance?.cancelAllNotifications() }

    @Suppress("DEPRECATION")
    override fun callAction(action: String): String? = try {
        val tm = c.getSystemService(TelecomManager::class.java)
        android.util.Log.i("TetherLink", "call: computer asked for ${action.substringBefore(':')}")
        when (action) {
            // Re-checked here: the call may have changed since the computer was told.
            "answer" -> if (c.call().str("state") != "ringing") "The call is no longer ringing" else { tm.acceptRingingCall(); null }
            "decline" -> if (c.call().str("state") == "idle") "There is no call" else if (tm.endCall()) null else "The phone refused"
            "mute" -> if (c.call().str("state") != "ringing") "The call is no longer ringing" else {
                audio.adjustStreamVolume(AudioManager.STREAM_RING, AudioManager.ADJUST_MUTE, 0); muted = true; null
            }
            "speaker.on", "speaker.off" ->
                if (c.call().str("state") != "active") "There is no call in progress" else setSpeaker(action == "speaker.on")
            "audio.phone" -> inCall { s -> s.usePhone(); { s.controls()?.str("route") != "bluetooth" } }
            "mic.off", "mic.on" -> inCall { s -> s.setMuted(action == "mic.off"); { s.controls()?.get("muted") == JsonPrimitive(action == "mic.off") } }
            "hold.on", "hold.off" -> inCall { s -> s.setHold(action == "hold.on"); { s.controls()?.str("phase") == if (action == "hold.on") "held" else "active" } }
            else -> if (action.startsWith("audio.bt:")) {
                val addr = action.removePrefix("audio.bt:")
                val s = CallService.live
                if (s != null && !s.canUse(addr)) "Your phone cannot send this call to the computer. On the phone, open Settings, Bluetooth, tap the gear next to the computer and turn on Calls."
                else inCall { svc -> svc.useBluetooth(addr); { svc.controls()?.str("btAddr").equals(addr, true) } }
            }
            else if (action.startsWith("tone.") && action.length == 6 && action[5] in "0123456789*#")
                inCall { s -> s.tone(action[5]); { true } }
            else "Unknown action"
        }
    } catch (e: SecurityException) { "Not allowed. Check Tether Link's permissions on the phone." }

    private val book = ContactBook(c)
    override fun contactBook() = book.list()
    override fun contactSave(e: ContactEdit) = book.save(e)
    override fun contactDelete(id: Long, rev: String) = book.delete(id, rev)
    override fun contactPhoto(id: Long) = book.photo(id)
    override fun contactMerge(ids: List<Long>, revs: List<String>) = book.merge(ids, revs)
    override fun contactCopy(id: Long, rev: String, accountType: String?, accountName: String?, move: Boolean) = book.copy(id, rev, accountType, accountName, move)
    override fun notifMarkRead(key: String) { NotifService.instance?.markRead(key) }
    override fun contactPhotoSet(id: Long, rev: String, jpeg: ByteArray?) = book.setPhoto(id, rev, jpeg)
    override fun recentCalls() = m.recentCalls()
    override fun contacts() = m.contactList()

    @SuppressLint("MissingPermission")
    override fun dial(number: String): String? {
        if (c.checkSelfPermission(Manifest.permission.CALL_PHONE) != PackageManager.PERMISSION_GRANTED)
            return "Allow Calls in Tether Link on the phone to place calls."
        val tm = c.getSystemService(TelecomManager::class.java)
        if (c.call().str("state") != "idle" || tm.isInCall) return "The phone is already in a call."
        val tel = c.getSystemService(TelephonyManager::class.java)
        // Asks the phone too, since emergency numbers differ by country and carrier.
        if (try { tel.isEmergencyNumber(number) } catch (_: Exception) { false }) return "Dial emergency numbers on the phone itself."
        tm.placeCall(Uri.fromParts("tel", number, null), null)
        return null
    }

    override fun btPair(address: String) = Bt.bond(c, address)
    override fun computer(bluetooth: String) { c.knowBluetooth(bluetooth) }
    // Android does not let a background app open a screen, so the user taps a notification instead.
    override fun openChat(thread: Long) {
        if (thread <= 0) return
        val app = android.provider.Telephony.Sms.getDefaultSmsPackage(c) ?: return
        val view = Intent(Intent.ACTION_VIEW, Uri.parse("content://mms-sms/conversations/$thread")).setPackage(app).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        tapToOpen(PendingIntent.getActivity(c, thread.toInt(), view, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT), "Open this chat", "Tap to reply in your texting app")
    }
    /** The app's own tap action, or else the app itself. */
    override fun notifOpen(key: String) {
        val item = NotifService.shown[key] ?: return
        val pi = item.open ?: c.packageManager.getLaunchIntentForPackage(item.pkg)?.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            ?.let { PendingIntent.getActivity(c, item.pkg.hashCode(), it, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT) } ?: return
        tapToOpen(pi, "Open in ${item.app}", "Tap to open what the computer showed")
    }
    /** This computer's page in Bluetooth settings, with its Calls and Audio switches where the phone has one. */
    override fun btSettings() {
        val d = Bt.computer(c, c.knownBluetooth())
        val name = d?.let(Bt::name) ?: "this computer"
        // The list, not the device's own page: some phones close that page at once, and a notification cannot tell.
        val page = Intent(android.provider.Settings.ACTION_BLUETOOTH_SETTINGS)
        val text = if (d == null) "Pair with $name, then turn on Calls for it" else "Tap the gear next to “$name”, then turn on Calls and Audio"
        tapToOpen(PendingIntent.getActivity(c, 7, page.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT), "Turn on Bluetooth calls", text)
    }
    private fun tapToOpen(pi: PendingIntent, title: String, text: String) {
        val nm = c.getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel("open", "Open from computer", NotificationManager.IMPORTANCE_HIGH))
        nm.notify(OPEN_ID, Notification.Builder(c, "open").setSmallIcon(R.drawable.ic_link).setContentTitle(title)
            .setContentText(text).setContentIntent(pi).setAutoCancel(true).setTimeoutAfter(120_000).build())
    }
    override fun moved(addresses: List<Pair<String, Int>>) = c.moved(addresses)

    /** Runs [f] on the main thread, then waits for the check it returns. */
    private fun inCall(f: (CallService) -> (() -> Boolean)): String? {
        if (c.call().str("state") != "active") return "There is no call in progress"
        val s = CallService.live ?: return NEEDS_SETUP
        val check = java.util.concurrent.CompletableFuture<() -> Boolean>()
        c.mainExecutor.execute { try { check.complete(f(s)) } catch (e: Exception) { check.completeExceptionally(e) } }
        val done = try { check.get(3, TimeUnit.SECONDS) } catch (_: Exception) { return "The phone did not do that." }
        repeat(40) { if (done()) { c.callChanged(); return null }; Thread.sleep(100) }
        c.callChanged()
        return "The phone did not do that."
    }
    fun liveFields(): Map<String, JsonElement> = buildMap {
        put("speaker", JsonPrimitive(speaker()))
        CallService.live?.controls()?.let { put("ctl", it) }
    }

    // ---- speakerphone ----
    private val speakerListener by lazy { AudioManager.OnCommunicationDeviceChangedListener { c.callChanged() } }

    fun watchSpeaker(on: Boolean) {
        if (Build.VERSION.SDK_INT < 31) return
        if (on) audio.addOnCommunicationDeviceChangedListener(c.mainExecutor, speakerListener)
        else audio.removeOnCommunicationDeviceChangedListener(speakerListener)
    }

    @Suppress("DEPRECATION")
    fun speaker(): Boolean = CallService.live?.speaker() ?:
        if (Build.VERSION.SDK_INT >= 31) audio.communicationDevice?.type == AudioDeviceInfo.TYPE_BUILTIN_SPEAKER
        else audio.isSpeakerphoneOn

    /** Android may give the Phone app priority, so this reports success only if the speaker really changed. */
    @Suppress("DEPRECATION")
    private fun setSpeaker(on: Boolean): String? {
        CallService.live?.takeIf { it.speaker() != null }?.let { s ->
            c.mainExecutor.execute { s.setSpeaker(on) }
            val ok = became(on)
            c.callChanged()
            return if (ok) null else "The phone did not switch the speaker. Use the phone's own button."
        }
        fun use(type: Int) {
            if (Build.VERSION.SDK_INT >= 31) audio.availableCommunicationDevices.find { it.type == type }?.let(audio::setCommunicationDevice)
        }
        if (Build.VERSION.SDK_INT < 31) audio.isSpeakerphoneOn = on
        else if (on) use(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER)
        else {
            // Dropping our request returns to a headset if there is one.
            audio.clearCommunicationDevice()
            if (!became(false)) use(AudioDeviceInfo.TYPE_BUILTIN_EARPIECE)
        }
        val ok = became(on)
        if (!ok) releaseSpeaker() // Leave no request behind that could take effect later.
        c.callChanged()
        return if (ok) null else NEEDS_SETUP
    }
    private fun became(on: Boolean): Boolean {
        repeat(10) { if (speaker() == on) return true; Thread.sleep(100) }
        return speaker() == on
    }
    @Suppress("DEPRECATION")
    fun releaseSpeaker() {
        if (Build.VERSION.SDK_INT >= 31) audio.clearCommunicationDevice()
    }

    fun unmute() {
        if (!muted) return
        muted = false
        try { audio.adjustStreamVolume(AudioManager.STREAM_RING, AudioManager.ADJUST_UNMUTE, 0) } catch (_: SecurityException) {}
    }

    override fun current(): List<JsonObject> =
        NotifService.shown.values.mapNotNull { it.json } + NotifService.routesJson() + c.call()
}

private const val OPEN_ID = 77

fun inCallAllowed(c: Context): Boolean = c.getSystemService(android.app.AppOpsManager::class.java)
    .unsafeCheckOpNoThrow("android:manage_ongoing_calls", android.os.Process.myUid(), c.packageName) == android.app.AppOpsManager.MODE_ALLOWED

private const val NEEDS_SETUP =
    "In-call controls need a one-time setup on this phone (\"Manage ongoing calls\"). Until then, use the phone's own buttons."

class BootReceiver : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) {
        try { LinkService.start(c) } catch (e: Exception) { android.util.Log.w("TetherLink", "could not start", e) }
    }
}
