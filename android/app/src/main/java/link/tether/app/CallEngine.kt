package link.tether.app

import android.content.Context
import android.content.Intent
import android.hardware.display.DisplayManager
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.media.projection.MediaProjection
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.WindowManager
import org.webrtc.*
import link.tether.protocol.CallDetails
import link.tether.protocol.Quality
import org.webrtc.audio.JavaAudioDeviceModule
import java.util.concurrent.Executors
import kotlin.concurrent.thread

/**
 * The media of a video call on Android: libwebrtc (camera, the phone's echo canceller, Opus, VP8,
 * DTLS-SRTP). The offer and answer go through [Video.peers], which binds their DTLS fingerprints to
 * the paired identities. All candidates are gathered before the description is sent, as the
 * desktop does, so no candidates trickle.
 *
 * Every call has three lines, in this order, as on the desktop: sound, camera, shared screen. The
 * screen line sends nothing until a share starts, so sharing needs no new offer.
 *
 * A group call is one peer connection per other person (a leg); the camera, the microphone and a
 * shared screen are captured once and sent on every leg.
 */
object CallEngine {
    private const val TAG = "TetherLink"
    private val worker = Executors.newSingleThreadExecutor { Thread(it, "tl-video-engine") }
    private var factory: PeerConnectionFactory? = null
    var egl: EglBase? = null; private set
    /** One peer connection per other person, by room. */
    class Leg(val room: String) {
        var pc: PeerConnection? = null
        var screenTx: RtpTransceiver? = null
        var camTx: RtpTransceiver? = null
        /** The screen line's mid, from the offer (the answerer hears tracks before it attaches). */
        var offerScreenMid: String? = null
        var remoteVideo: VideoTrack? = null
        var remoteScreen: VideoTrack? = null
        /** Where this person's camera and shared screen draw (a group call's tiles). */
        val cam = Sink()
        val screen = Sink()
        /** The first leg also draws into the two-person call screen's views. */
        var main = false
        @Volatile var up = false
        /** The other side asked for no camera on this leg (its tile is off screen). */
        @Volatile var viewOff = false
    }
    private val legs = java.util.concurrent.ConcurrentHashMap<String, Leg>()
    fun leg(room: String) = legs[room]
    /** Demo mode (VideoDemo, debug builds): views to draw into, with no camera, call or network. */
    fun demoStart(c: Context) = synchronized(Video) {
        if (egl != null) return@synchronized
        PeerConnectionFactory.initialize(PeerConnectionFactory.InitializationOptions.builder(c.applicationContext).createInitializationOptions())
        egl = EglBase.create()
    }
    fun demoLeg(room: String) = legs.getOrPut(room) { Leg(room) }
    private var localUp = false
    private var capturer: CameraVideoCapturer? = null
    private var helper: SurfaceTextureHelper? = null
    private var videoSource: VideoSource? = null
    private var localVideo: VideoTrack? = null
    private var localAudio: AudioTrack? = null
    // The screen being shared: only between a granted consent and Stop.
    private var screenCap: ScreenCapturerAndroid? = null
    private var screenHelper: SurfaceTextureHelper? = null
    private var screenSource: VideoSource? = null
    private var screenTrack: VideoTrack? = null
    private var displays: DisplayManager.DisplayListener? = null
    @Volatile var sharing = false; private set
    private var app: Context? = null
    private var front = true
    @Volatile var camOn = true; private set
    @Volatile var micOn = true; private set
    @Volatile var speakerOn = true; private set
    private var held = false
    private var oldMode = AudioManager.MODE_NORMAL

    /** Where the call screen draws; set and cleared by the screen. */
    class Sink : VideoSink { @Volatile var to: VideoSink? = null; override fun onFrame(f: VideoFrame) { to?.onFrame(f) } }
    val localSink = Sink()
    val remoteSink = Sink()
    /** The other side's shared screen. */
    val screenSink = Sink()

    /** For the Settings test buttons. */
    fun factory(c: Context): PeerConnectionFactory = synchronized(this) { ensureFactory(c) }
    private fun ensureFactory(c: Context): PeerConnectionFactory {
        factory?.let { return it }
        PeerConnectionFactory.initialize(PeerConnectionFactory.InitializationOptions.builder(c.applicationContext).createInitializationOptions())
        // Keep the network list warm: started fresh with each peer connection, the monitor can report
        // no networks yet, and gathering then ends at once with no candidates at all.
        NetworkMonitor.getInstance().startMonitoring(c.applicationContext, "")
        val e = EglBase.create()
        egl = e
        val adm = JavaAudioDeviceModule.builder(c.applicationContext)
            .setUseHardwareAcousticEchoCanceler(true).setUseHardwareNoiseSuppressor(true).createAudioDeviceModule()
        return PeerConnectionFactory.builder()
            .setAudioDeviceModule(adm)
            .setVideoEncoderFactory(DefaultVideoEncoderFactory(e.eglBaseContext, true, true))
            .setVideoDecoderFactory(DefaultVideoDecoderFactory(e.eglBaseContext))
            .createPeerConnectionFactory().also { factory = it }
    }

    /** Caller: the other side of [room] picked up. */
    fun offer(c: Context, call: VCall, room: String = call.room) = worker.execute {
        try {
            val (l, p) = setup(c, call, room)
            for (k in listOf(MediaStreamTrack.MediaType.MEDIA_TYPE_AUDIO, MediaStreamTrack.MediaType.MEDIA_TYPE_VIDEO, MediaStreamTrack.MediaType.MEDIA_TYPE_VIDEO))
                p.addTransceiver(k, RtpTransceiver.RtpTransceiverInit(RtpTransceiver.RtpTransceiverDirection.SEND_RECV))
            attach(l, p)
            p.createOffer(sdp(room) { o -> p.setLocalDescription(done(room) { gathered(room, p) { Video.peers?.sendSdp(room, it) } }, o) }, MediaConstraints())
        } catch (e: Exception) { fail(room, e) }
    }
    /** Callee: the offer for [room] arrived after we answered. */
    fun answer(c: Context, call: VCall, sdp: String, room: String = call.room) = worker.execute {
        try {
            val (l, p) = setup(c, call, room)
            l.offerScreenMid = screenMidOf(sdp)
            p.setRemoteDescription(done(room) {
                attach(l, p)
                p.createAnswer(sdp(room) { a -> p.setLocalDescription(done(room) { gathered(room, p) { Video.peers?.sendSdp(room, it) } }, a) }, MediaConstraints())
            }, SessionDescription(SessionDescription.Type.OFFER, sdp))
        } catch (e: Exception) { fail(room, e) }
    }
    fun remoteAnswer(sdp: String, room: String) = worker.execute { legs[room]?.pc?.setRemoteDescription(done(room) {}, SessionDescription(SessionDescription.Type.ANSWER, sdp)) }

    private fun fail(room: String, e: Exception) {
        Log.w(TAG, "video: the call could not start: ${e.message}")
        Video.legFailed(room, "The call could not connect.")
    }

    /** The camera, microphone and sound route: once per call, for every leg. */
    private fun local(c: Context, call: VCall): PeerConnectionFactory {
        val f = ensureFactory(c)
        if (localUp) return f
        localUp = true
        app = c.applicationContext
        audioOn(c, call.kind == "video")
        localAudio = f.createAudioTrack("tl-a", f.createAudioSource(MediaConstraints()))
        if (call.kind == "video") startCamera(c, f) else camOn = false
        app?.let { c2 -> runCatching { c2.startForegroundService(Intent(c2, VideoCallService::class.java)) } }
        return f
    }
    private fun setup(c: Context, call: VCall, room: String): Pair<Leg, PeerConnection> {
        legs[room]?.pc?.let { return legs[room]!! to it }
        val f = local(c, call)
        startPoll()
        val net = NetVideo.cfg
        val cfg = PeerConnection.RTCConfiguration(NetVideo.iceServers(net)).apply {
            sdpSemantics = PeerConnection.SdpSemantics.UNIFIED_PLAN
            bundlePolicy = PeerConnection.BundlePolicy.MAXBUNDLE
            rtcpMuxPolicy = PeerConnection.RtcpMuxPolicy.REQUIRE
            continualGatheringPolicy = PeerConnection.ContinualGatheringPolicy.GATHER_ONCE
            candidateNetworkPolicy = PeerConnection.CandidateNetworkPolicy.ALL
            // STUN and TURN only when set in Settings; relay only when the user chose it.
            if (net.relayOnly && !net.lanOnly && net.turn.isNotEmpty()) iceTransportsType = PeerConnection.IceTransportsType.RELAY
        }
        val l = Leg(room).also { it.main = legs.isEmpty() }
        val p = f.createPeerConnection(cfg, observer(l)) ?: throw IllegalStateException("no peer connection")
        l.pc = p
        legs[room] = l
        return l to p
    }
    /** The second video line of an offer is the shared screen. */
    private fun screenMidOf(sdp: String): String? {
        var video = 0; var inVideo = false
        for (l in sdp.lineSequence()) {
            if (l.startsWith("m=")) inVideo = l.startsWith("m=video")
            else if (inVideo && l.startsWith("a=mid:")) { video++; inVideo = false; if (video == 2) return l.removePrefix("a=mid:").trim() }
        }
        return null
    }
    /**
     * Our tracks on the lines, in order (sound, camera, screen), each able to send and receive.
     * Called once per call: libwebrtc disposes the transceivers it handed out before each time
     * they are asked for again, so they are never asked for anywhere else.
     */
    private fun attach(l: Leg, p: PeerConnection) {
        val ts = p.transceivers
        val audio = ts.firstOrNull { it.mediaType == MediaStreamTrack.MediaType.MEDIA_TYPE_AUDIO }
        val vids = ts.filter { it.mediaType == MediaStreamTrack.MediaType.MEDIA_TYPE_VIDEO }
        (listOfNotNull(audio) + vids.take(2)).forEach { it.setDirection(RtpTransceiver.RtpTransceiverDirection.SEND_RECV) }
        audio?.sender?.setTrack(localAudio, false)
        vids.getOrNull(0)?.sender?.setTrack(localVideo, false)
        l.camTx = vids.getOrNull(0)
        l.screenTx = vids.getOrNull(1)
        audioParams(audio)
        camParams(l.camTx, l.viewOff)
        // Someone who joins while this phone shares gets the share at once.
        screenTrack?.let { t -> l.screenTx?.sender?.setTrack(t, false); shareParams(l.screenTx, Video.SHARE_FPS) }
    }
    private fun isScreen(l: Leg, t: RtpTransceiver): Boolean {
        val mid = t.mid ?: return false
        return mid == (runCatching { l.screenTx?.mid }.getOrNull() ?: l.offerScreenMid)
    }
    private fun startCamera(c: Context, f: PeerConnectionFactory) {
        val en = Camera2Enumerator(c)
        val name = en.deviceNames.firstOrNull { en.isFrontFacing(it) } ?: en.deviceNames.firstOrNull()
        if (name == null || c.checkSelfPermission(android.Manifest.permission.CAMERA) != android.content.pm.PackageManager.PERMISSION_GRANTED) {
            camOn = false
            return
        }
        front = en.isFrontFacing(name)
        val cap = en.createCapturer(name, null)
        val h = SurfaceTextureHelper.create("tl-camera", egl!!.eglBaseContext)
        val src = f.createVideoSource(false)
        cap.initialize(h, c.applicationContext, src.capturerObserver)
        VideoQuality.limits().let { q -> cap.startCapture(q.camW, q.camH, q.camFps) }
        capturer = cap; helper = h; videoSource = src
        localVideo = f.createVideoTrack("tl-v", src).also { it.addSink(localSink) }
        camOn = true
    }
    /** Waits until every local candidate is in the description, then hands it over. */
    private fun gathered(room: String, p: PeerConnection, send: (String) -> Unit) {
        thread {
            val end = System.currentTimeMillis() + 3000
            while (p.iceGatheringState() != PeerConnection.IceGatheringState.COMPLETE && System.currentTimeMillis() < end) Thread.sleep(20)
            val d = p.localDescription?.description ?: return@thread
            try { send(d) } catch (e: Exception) { fail(room, e) }
        }
    }

    private fun observer(l: Leg) = object : PeerConnection.Observer {
        override fun onIceConnectionChange(s: PeerConnection.IceConnectionState) {
            when (s) {
                PeerConnection.IceConnectionState.CONNECTED, PeerConnection.IceConnectionState.COMPLETED -> {
                    if (l.room == "sfu") { worker.execute { sfuUp() }; Video.reconnecting(false); return }
                    val p = l.pc
                    l.up = true
                    if (p == null) Video.legUp(l.room, null) else p.getStats { r ->
                        val path = runCatching { NetVideo.pathOf(r) }.getOrNull()
                        Log.i(TAG, "video: connected, path ${path ?: "unknown"}")
                        Video.legUp(l.room, path); Video.reconnecting(false)
                    }
                }
                PeerConnection.IceConnectionState.DISCONNECTED -> Video.reconnecting(true)
                PeerConnection.IceConnectionState.FAILED -> if (l.room == "sfu") Video.say("The connection to the group-call server was lost.") else Video.legFailed(l.room, "The connection was lost.")
                else -> {}
            }
        }
        override fun onTrack(t: RtpTransceiver) {
            if (l.room == "sfu") return
            val v = t.receiver.track() as? VideoTrack ?: return
            if (isScreen(l, t)) { l.remoteScreen = v; v.addSink(l.screen); if (l.main) v.addSink(screenSink) }
            else { l.remoteVideo = v; v.addSink(l.cam); if (l.main) v.addSink(remoteSink) }
        }
        override fun onSignalingChange(s: PeerConnection.SignalingState) {}
        override fun onIceConnectionReceivingChange(b: Boolean) {}
        override fun onIceGatheringChange(s: PeerConnection.IceGatheringState) {}
        override fun onIceCandidate(c: IceCandidate) {}
        override fun onIceCandidatesRemoved(c: Array<out IceCandidate>) {}
        override fun onAddStream(s: MediaStream) {}
        override fun onRemoveStream(s: MediaStream) {}
        override fun onDataChannel(d: DataChannel) {}
        override fun onRenegotiationNeeded() {}
    }

    // ---- controls ----
    fun mute(on: Boolean) = worker.execute { micOn = !on; localAudio?.setEnabled(micOn && !held) }
    fun camera(on: Boolean) = worker.execute {
        val cap = capturer ?: return@execute
        camOn = on
        localVideo?.setEnabled(on)
        if (on) VideoQuality.limits().let { q -> cap.startCapture(q.camW, q.camH, q.camFps) } else runCatching { cap.stopCapture() }
    }
    fun switchCamera() = worker.execute { capturer?.switchCamera(object : CameraVideoCapturer.CameraSwitchHandler {
        override fun onCameraSwitchDone(isFront: Boolean) { front = isFront }
        override fun onCameraSwitchError(e: String?) { Video.say("Could not switch camera.") }
    }) }
    fun isFront() = front
    fun hold(on: Boolean) = worker.execute { held = on; localAudio?.setEnabled(micOn && !on) }
    fun speaker(on: Boolean) = worker.execute {
        val am = app?.getSystemService(AudioManager::class.java) ?: return@execute
        speakerOn = on
        val want = if (on) AudioDeviceInfo.TYPE_BUILTIN_SPEAKER else AudioDeviceInfo.TYPE_BUILTIN_EARPIECE
        // Headphones and Bluetooth headsets win when connected.
        val dev = am.availableCommunicationDevices.firstOrNull { it.type in setOf(AudioDeviceInfo.TYPE_BLUETOOTH_SCO, AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_USB_HEADSET, AudioDeviceInfo.TYPE_BLE_HEADSET) }
            ?: am.availableCommunicationDevices.firstOrNull { it.type == want }
        if (dev != null) am.setCommunicationDevice(dev) else am.clearCommunicationDevice()
    }
    private fun audioOn(c: Context, loud: Boolean) {
        val am = c.getSystemService(AudioManager::class.java)
        oldMode = am.mode
        am.mode = AudioManager.MODE_IN_COMMUNICATION
        speakerOn = loud
        speaker(loud)
    }

    // ---- sharing this phone's screen ----
    /** Size to capture: the screen's own shape, at most 1080 on its short side and 1920 on its long. */
    private fun shareSize(c: Context): Pair<Int, Int> {
        val b = c.getSystemService(WindowManager::class.java).maximumWindowMetrics.bounds
        val (w, h) = b.width() to b.height()
        val scale = minOf(1.0, 1080.0 / minOf(w, h), 1920.0 / maxOf(w, h))
        fun even(x: Int) = maxOf(2, (x * scale / 2).toInt() * 2)
        return even(w) to even(h)
    }
    /**
     * Starts sending the screen. Only after the system's consent, and only from [VideoCallService]
     * once it runs as a media-projection service (Android 14 checks the order). [done] says whether
     * capture started.
     */
    fun startShare(c: Context, consent: Intent, fps: Int, done: (Boolean) -> Unit) = worker.execute {
        val f = factory; val e = egl
        if (f == null || e == null || (legs.isEmpty() && sfu == null) || sharing) { done(false); return@execute }
        try {
            val cap = ScreenCapturerAndroid(consent, object : MediaProjection.Callback() {
                // Stopped from the system (the status bar's cast chip, or another app took over).
                override fun onStop() { if (sharing) Video.stopShare("off", "Screen sharing stopped.") }
            })
            val h = SurfaceTextureHelper.create("tl-screen", e.eglBaseContext)
            val src = f.createVideoSource(true)
            cap.initialize(h, c.applicationContext, src.capturerObserver)
            val (w, ht) = shareSize(c)
            cap.startCapture(w, ht, fps)
            val track = f.createVideoTrack("tl-s", src)
            for (l in legs.values) { l.screenTx?.sender?.setTrack(track, false); shareParams(l.screenTx, fps) }
            sfuShare(track, fps)
            screenCap = cap; screenHelper = h; screenSource = src; screenTrack = track; sharing = true
            // Turning the phone changes the screen's shape: capture the new shape.
            val dm = c.getSystemService(DisplayManager::class.java)
            val l = object : DisplayManager.DisplayListener {
                override fun onDisplayChanged(id: Int) { worker.execute { if (sharing) { val (nw, nh) = shareSize(c); screenCap?.changeCaptureFormat(nw, nh, fps) } } }
                override fun onDisplayAdded(id: Int) {}
                override fun onDisplayRemoved(id: Int) {}
            }
            dm.registerDisplayListener(l, Handler(Looper.getMainLooper()))
            displays = l
            done(true)
        } catch (ex: Exception) {
            Log.w(TAG, "video: screen sharing could not start: ${ex.message}")
            releaseShare(c)
            done(false)
        }
    }
    /** A shared screen keeps its resolution and gives up pictures per second first, so text stays readable. */
    private fun shareParams(tx: RtpTransceiver?, fps: Int) {
        val sender = tx?.sender ?: return
        val q = VideoQuality.limits()
        sender.parameters?.let { p ->
            p.degradationPreference = RtpParameters.DegradationPreference.MAINTAIN_RESOLUTION
            p.encodings.forEach { it.active = true; it.maxFramerate = minOf(fps, q.shareFps); it.maxBitrateBps = q.shareMaxBps }
            sender.setParameters(p)
        }
    }
    /**
     * The camera under the Settings' caps; libwebrtc's congestion control picks the rate below
     * them and may lower size and rate together (BALANCED). Paused when the other side does not
     * show it, or when the connection is too slow for pictures (sound continues).
     */
    private fun camParams(tx: RtpTransceiver?, viewOff: Boolean = false) {
        val sender = runCatching { tx?.sender }.getOrNull() ?: return
        val q = VideoQuality.limits()
        sender.parameters?.let { p ->
            p.degradationPreference = RtpParameters.DegradationPreference.BALANCED
            p.encodings.forEach { it.active = !viewOff && !slowPaused; it.maxBitrateBps = q.camMaxBps; it.maxFramerate = q.camFps }
            sender.setParameters(p)
        }
    }
    /** Sound goes first: the highest priority on the network and for the rate. */
    private fun audioParams(tx: RtpTransceiver?) {
        val sender = runCatching { tx?.sender }.getOrNull() ?: return
        sender.parameters?.let { p ->
            p.encodings.forEach { it.networkPriority = 3 /* high */; it.bitratePriority = 4.0 }
            sender.setParameters(p)
        }
    }
    /** New Settings during a call. */
    fun applyQuality() = worker.execute {
        val q = VideoQuality.limits()
        if (camOn) runCatching { capturer?.changeCaptureFormat(q.camW, q.camH, q.camFps) }
        reapplyCam()
        if (sharing) { for (l in legs.values) shareParams(l.screenTx, q.shareFps); sfu?.send?.getOrNull(2)?.let { shareParams(it, q.shareFps) } }
    }
    private fun reapplyCam() {
        for (l in legs.values) if (l.pc != null) camParams(l.camTx, l.viewOff)
        sfu?.let { camParams(it.send.getOrNull(1)) }
    }

    // ---- statistics: Call details and the sound-only fallback ----
    private class Prev(val at: Long, val sent: Long, val recv: Long, val lost: Long, val got: Long)
    private val prev = HashMap<String, Prev>()
    private val bwe = HashMap<String, Long>()
    private var fallback = Quality.Fallback()
    @Volatile private var slowPaused = false
    @Volatile private var polling = false
    private fun startPoll() {
        if (polling) return
        polling = true
        fallback = Quality.Fallback()
        thread(isDaemon = true, name = "tl-video-stats") {
            while (polling) {
                try { Thread.sleep(2000) } catch (_: InterruptedException) { break }
                if (polling) worker.execute { pollOnce() }
            }
        }
    }
    private fun stopPoll() {
        polling = false; prev.clear(); bwe.clear()
        if (slowPaused) { slowPaused = false; Video.slow(false) }
        Video.clearDetails()
    }
    private fun pollOnce() {
        for (l in legs.values) { val p = l.pc ?: continue; runCatching { p.getStats { r -> worker.execute { took(l.room, r, l) } } } }
        sfu?.let { s -> runCatching { s.pc.getStats { r -> worker.execute { took("sfu", r, null) } } } }
    }
    /**
     * Debug builds only, for testing the sound-only fallback without shaping the network: a file
     * "test-bwe" in the app's private folder (adb shell run-as) holds the estimate to use, in bits
     * per second. A release build never reads it.
     */
    private fun testBwe(): Long? {
        val c = app ?: return null
        if (c.applicationInfo.flags and android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE == 0) return null
        return runCatching { java.io.File(c.filesDir, "test-bwe").takeIf { it.exists() }?.readText()?.trim()?.toLong() }.getOrNull()
    }
    private fun took(room: String, r: RTCStatsReport, l: Leg?) {
        if (!polling || (l != null && legs[room] !== l) || (l == null && sfu == null)) return
        val s = r.statsMap
        fun num(st: RTCStats?, k: String) = (st?.members?.get(k) as? Number)?.toDouble()
        fun str(st: RTCStats?, k: String) = st?.members?.get(k)?.toString()
        val pair = s.values.firstOrNull { it.type == "transport" }?.members?.get("selectedCandidatePairId")?.let { s[it.toString()] }
            ?: s.values.firstOrNull { it.type == "candidate-pair" && it.members["nominated"] == true && it.members["state"] == "succeeded" }
        val local = str(pair, "localCandidateId")?.let { s[it] }
        val relay = local?.takeIf { str(it, "candidateType") == "relay" }?.let { CallDetails.redact(str(it, "address") ?: str(it, "ip") ?: "", num(it, "port")?.toInt()) }
        val camMid = runCatching { if (l != null) l.camTx?.mid else sfu?.send?.getOrNull(1)?.mid }.getOrNull()
        val shareMid = runCatching { if (l != null) l.screenTx?.mid ?: l.offerScreenMid else sfu?.send?.getOrNull(2)?.mid }.getOrNull()
        val outs = s.values.filter { it.type == "outbound-rtp" }
        val ins = s.values.filter { it.type == "inbound-rtp" }
        fun pic(st: RTCStats?) = num(st, "frameWidth")?.let { w -> CallDetails.Pic(w.toInt(), num(st, "frameHeight")?.toInt() ?: 0, num(st, "framesPerSecond") ?: 0.0) }
        val outCam = outs.firstOrNull { str(it, "kind") == "video" && str(it, "mid") == camMid }
        val outShare = outs.firstOrNull { str(it, "kind") == "video" && str(it, "mid") == shareMid }
        // Through the server, everyone's pictures arrive on seats: Call details shows the totals.
        val inCam = if (l == null) null else ins.firstOrNull { str(it, "kind") == "video" && str(it, "mid") == camMid }
        val inShare = if (l == null) null else ins.firstOrNull { str(it, "kind") == "video" && str(it, "mid") == shareMid }
        val impl = str(outCam, "encoderImplementation")?.lowercase()
        val encoder = when {
            impl == null || impl == "unknown" -> null
            "libvpx" in impl || "software" in impl -> "software"
            else -> "hardware"
        }
        val now = System.currentTimeMillis()
        val sent = outs.sumOf { num(it, "bytesSent")?.toLong() ?: 0L }
        val recv = ins.sumOf { num(it, "bytesReceived")?.toLong() ?: 0L }
        val lost = ins.sumOf { num(it, "packetsLost")?.toLong() ?: 0L }
        val got = ins.sumOf { num(it, "packetsReceived")?.toLong() ?: 0L }
        val p0 = prev[room]
        prev[room] = Prev(now, sent, recv, lost, got)
        val secs = p0?.let { (now - it.at) / 1000.0 }?.takeIf { it > 0.5 }
        val lossIn = p0?.let { val dl = lost - it.lost; val dg = got - it.got; if (dl + dg > 0) dl.coerceAtLeast(0).toDouble() / (dl + dg) else 0.0 }
        val lossOut = s.values.filter { it.type == "remote-inbound-rtp" }.mapNotNull { num(it, "fractionLost") }.maxOrNull()
        val jitter = ins.filter { str(it, "kind") == "audio" }.mapNotNull { num(it, "jitter") }.maxOrNull()?.let { it * 1000 }
        val allow = num(pair, "availableOutgoingBitrate")
        val snap = CallDetails.Snapshot(
            path = if (l == null) "server" else NetVideo.pathOf(r), relay = relay,
            rttMs = num(pair, "currentRoundTripTime")?.let { Math.round(it * 1000).toInt() },
            lossIn = lossIn, lossOut = lossOut, jitterMs = jitter,
            sendKbps = secs?.let { (sent - p0.sent) * 8 / it / 1000 }, recvKbps = secs?.let { (recv - p0.recv) * 8 / it / 1000 },
            allowKbps = allow?.let { it / 1000 }, myCam = pic(outCam), myShare = pic(outShare)?.takeIf { sharing },
            theirCam = pic(inCam), theirShare = pic(inShare), camPaused = slowPaused && camOn, encoder = encoder, frameE2ee = l == null,
        )
        Video.details(room, snap)
        // Too slow for pictures: the camera pauses (sound continues), by the slowest connection.
        if (allow != null) bwe[room] = testBwe() ?: allow.toLong()
        val least = bwe.values.minOrNull() ?: return
        val send = if (VideoQuality.audioFallback) fallback.step(least, now) else true
        if (send == slowPaused) {
            slowPaused = !send
            Log.i(TAG, "video: pictures ${if (slowPaused) "paused, the connection is too slow" else "resumed"}")
            reapplyCam()
            Video.slow(slowPaused)
        }
    }
    /** Stops capture and releases the projection and its virtual display at once. */
    fun stopShare(c: Context) { sharing = false; worker.execute { releaseShare(c) } }
    private fun releaseShare(c: Context) {
        sharing = false
        displays?.let { c.getSystemService(DisplayManager::class.java).unregisterDisplayListener(it) }
        displays = null
        legs.values.forEach { l -> runCatching { l.screenTx?.sender?.setTrack(null, false) } }
        sfuShare(null, 0)
        runCatching { screenCap?.stopCapture() }
        screenCap?.dispose(); screenCap = null
        screenTrack?.dispose(); screenTrack = null
        screenSource?.dispose(); screenSource = null
        screenHelper?.dispose(); screenHelper = null
    }

    /** Ends one leg of a group call; the camera and sound go on for the others. */
    fun stopLeg(room: String) = worker.execute { legs.remove(room)?.let { dropLeg(it) } }
    private fun dropLeg(l: Leg) {
        bwe.remove(l.room); prev.remove(l.room); Video.dropDetails(l.room)
        l.remoteVideo?.let { it.removeSink(l.cam); it.removeSink(remoteSink) }
        l.remoteScreen?.let { it.removeSink(l.screen); it.removeSink(screenSink) }
        l.remoteVideo = null; l.remoteScreen = null; l.screenTx = null; l.camTx = null
        runCatching { l.pc?.dispose() }
        l.pc = null
    }
    /** Stop drawing a person's camera (their tile is not on screen) and ask them to stop sending it. */
    fun viewCam(room: String, on: Boolean) = worker.execute { legs[room]?.remoteVideo?.setEnabled(on) }
    /** The other side asked us to pause (or resume) our camera on its leg. */
    fun sendCam(room: String, on: Boolean) = worker.execute {
        val l = legs[room] ?: return@execute
        l.viewOff = !on
        camParams(l.camTx, l.viewOff)
    }
    fun legCount() = legs.size

    fun stop() = worker.execute {
        if (!localUp && legs.isEmpty()) return@execute
        app?.let { releaseShare(it) }
        localUp = false
        stopPoll()
        runCatching { capturer?.stopCapture() }
        capturer?.dispose(); capturer = null
        localVideo?.removeSink(localSink)
        sfuDrop()
        legs.values.forEach { dropLeg(it) }
        legs.clear()
        localVideo = null; localAudio = null
        videoSource?.dispose(); videoSource = null
        helper?.dispose(); helper = null
        micOn = true; camOn = true; held = false
        app?.let { c ->
            val am = c.getSystemService(AudioManager::class.java)
            am.clearCommunicationDevice(); am.mode = oldMode
            c.stopService(Intent(c, VideoCallService::class.java))
        }
    }

    // ---- through a group-call server (docs/PROTOCOL.md "Group-call server") ----
    /**
     * One peer connection to the server for the whole call, in the fixed layout the server
     * expects: our sound, camera and screen (send only), then for each of its 8 seats a sound,
     * camera and screen to receive. Every frame is encrypted before it leaves and decrypted after
     * it arrives by libwebrtc's FrameCryptor, in the layout core/src/sframe.rs uses, with the room's
     * per-epoch media key, so the server forwards frames it cannot read. Nothing is sent before a
     * key is set.
     */
    private class Sfu(val pc: PeerConnection, val keys: FrameCryptorKeyProvider) {
        val cryptors = mutableListOf<FrameCryptor>()
        var send: List<RtpTransceiver> = emptyList()
        var recv: List<RtpTransceiver> = emptyList()
        /** Who sits where (fingerprint → seat) as last applied. */
        var seats: Map<String, Int> = emptyMap()
        var senders: List<FrameCryptor> = emptyList()
        /** The share slot's, made when a share first starts (libwebrtc cannot make one for a sender without a track). */
        var shareCryptor: FrameCryptor? = null
        var keyIndex = 0
        @Volatile var up = false
    }
    private var sfu: Sfu? = null
    // Only the state goes to the log (ok, missing key, could not decrypt), never content.
    private fun watchCryptor(fc: FrameCryptor) = fc.setObserver { who, state -> Log.i(TAG, "video: frame encryption $who: $state") }
    /**
     * Puts [track] on the server connection's share slot (null takes it off). The slot is paused
     * while its encryption is attached, so no picture ever leaves it unencrypted.
     */
    private fun sfuShare(track: VideoTrack?, fps: Int) {
        val s = sfu ?: return
        val tx = s.send.getOrNull(2) ?: return
        if (track == null) { runCatching { tx.sender.setTrack(null, false) }; return }
        val f = factory ?: return
        tx.sender.parameters?.let { p -> p.encodings.forEach { it.active = false }; tx.sender.setParameters(p) }
        tx.sender.setTrack(track, false)
        if (s.shareCryptor == null) {
            val fc = FrameCryptorFactory.createFrameCryptorForRtpSender(f, tx.sender, "me-2", FrameCryptorAlgorithm.AES_GCM, s.keys)
            watchCryptor(fc)
            fc.keyIndex = s.keyIndex
            fc.setEnabled(true)
            s.shareCryptor = fc; s.senders = s.senders + fc; s.cryptors += fc
        }
        shareParams(tx, fps)
    }
    const val SEATS = 8
    /** Starts the session; [join] sends the offer to the server and returns its answer (blocking). */
    fun sfuStart(c: Context, call: VCall, key: Pair<Int, ByteArray>, join: (String) -> String, failed: (String) -> Unit) = worker.execute {
        Log.i(TAG, "video: group-call server: joining")
        if (sfu != null) return@execute
        try {
            val f = local(c, call)
            val net = NetVideo.cfg
            val cfg = PeerConnection.RTCConfiguration(NetVideo.iceServers(net)).apply {
                sdpSemantics = PeerConnection.SdpSemantics.UNIFIED_PLAN
                bundlePolicy = PeerConnection.BundlePolicy.MAXBUNDLE
                rtcpMuxPolicy = PeerConnection.RtcpMuxPolicy.REQUIRE
                continualGatheringPolicy = PeerConnection.ContinualGatheringPolicy.GATHER_ONCE
                if (net.relayOnly && !net.lanOnly && net.turn.isNotEmpty()) iceTransportsType = PeerConnection.IceTransportsType.RELAY
            }
            val holder = Leg("sfu")
            val pc = f.createPeerConnection(cfg, observer(holder)) ?: throw IllegalStateException("no peer connection")
            holder.pc = pc
            // Shared key, LiveKit's salt, no ratcheting, the 16-key ring; frames are dropped, not
            // sent in clear, until a key is set.
            val magic = ByteArray(8).also { java.security.SecureRandom().nextBytes(it) }
            val keys = FrameCryptorFactory.createFrameCryptorKeyProvider(true, "LKFrameEncryptionKey".toByteArray(), 0, magic, 10, 16, true, FrameCryptorKeyDerivationAlgorithm.PBKDF2)
            val s = Sfu(pc, keys)
            val init = { d: RtpTransceiver.RtpTransceiverDirection -> RtpTransceiver.RtpTransceiverInit(d) }
            val A = MediaStreamTrack.MediaType.MEDIA_TYPE_AUDIO; val V = MediaStreamTrack.MediaType.MEDIA_TYPE_VIDEO
            val SO = RtpTransceiver.RtpTransceiverDirection.SEND_ONLY; val RO = RtpTransceiver.RtpTransceiverDirection.RECV_ONLY
            s.send = listOf(pc.addTransceiver(A, init(SO)), pc.addTransceiver(V, init(SO)), pc.addTransceiver(V, init(SO)))
            s.recv = (0 until SEATS).flatMap { listOf(pc.addTransceiver(A, init(RO)), pc.addTransceiver(V, init(RO)), pc.addTransceiver(V, init(RO))) }
            // Only what the server forwards: Opus and VP8 (with its retransmissions). With every
            // codec on all 27 lines the offer is over 60 KB, past the server's message limit.
            fun only(caps: RtpCapabilities, name: String): List<RtpCapabilities.CodecCapability> {
                val main = caps.codecs.filter { it.name.equals(name, true) }
                val pts = main.map { it.preferredPayloadType.toString() }.toSet()
                return main + caps.codecs.filter { it.name.equals("rtx", true) && it.parameters?.get("apt") in pts }
            }
            for (t in s.send + s.recv) {
                val kind = t.mediaType
                val caps = if (t.direction == SO) f.getRtpSenderCapabilities(kind) else f.getRtpReceiverCapabilities(kind)
                val err = t.setCodecPreferences(only(caps, if (kind == A) "opus" else "VP8"))
                if (err?.isError == true) Log.w(TAG, "video: group-call server: codec choice not taken: ${err.error()?.message}")
            }
            s.send[0].sender.setTrack(localAudio, false)
            s.send[1].sender.setTrack(localVideo, false)
            s.senders = s.send.take(2).mapIndexed { i, t -> FrameCryptorFactory.createFrameCryptorForRtpSender(f, t.sender, "me-$i", FrameCryptorAlgorithm.AES_GCM, keys) }
            s.cryptors += s.senders
            s.recv.forEachIndexed { i, t -> s.cryptors += FrameCryptorFactory.createFrameCryptorForRtpReceiver(f, t.receiver, "seat-$i", FrameCryptorAlgorithm.AES_GCM, keys) }
            sfu = s
            setKey(s, key)
            audioParams(s.send[0])
            camParams(s.send[1])
            startPoll()
            s.cryptors.forEach { fc -> watchCryptor(fc); fc.setEnabled(true) }
            screenTrack?.let { sfuShare(it, Video.SHARE_FPS) }
            pc.createOffer(sdp("sfu") { o -> pc.setLocalDescription(done("sfu") {
                gathered("sfu", pc) { offer ->
                    val answer = try { join(offer) } catch (e: Exception) { Log.w(TAG, "video: group-call server: join refused: ${e.message}"); worker.execute { sfuDrop() }; failed(e.message ?: "The group-call server could not be joined."); return@gathered }
                    worker.execute { if (sfu === s) pc.setRemoteDescription(done("sfu") {}, SessionDescription(SessionDescription.Type.ANSWER, answer)) }
                }
            }, o) }, MediaConstraints())
        } catch (e: Exception) {
            Log.w(TAG, "video: could not start the group-call server connection: ${e.message}")
            sfuDrop()
            failed("The group-call server connection could not start.")
        }
    }
    private fun setKey(s: Sfu, key: Pair<Int, ByteArray>) {
        s.keys.setSharedKey(key.first, key.second)
        s.keyIndex = key.first
        s.senders.forEach { it.keyIndex = key.first }
    }
    /** A new room key (someone left or was removed): encrypt with it from now on. */
    fun sfuKey(key: Pair<Int, ByteArray>) = worker.execute { sfu?.let { s -> if (s.senders.firstOrNull()?.keyIndex != key.first) setKey(s, key) } }
    /** Who sits where: each other person's seat draws into their tile ("s:fp"). */
    fun sfuSeats(seats: Map<String, Int>) = worker.execute {
        val s = sfu ?: return@execute
        if (seats == s.seats) return@execute
        for ((fp, _) in s.seats) if (fp !in seats) legs.remove("s:$fp")?.let { dropLeg(it) }
        for ((fp, seat) in seats) {
            val room = "s:$fp"
            if (s.seats[fp] == seat && legs.containsKey(room)) continue
            legs.remove(room)?.let { dropLeg(it) }
            val l = Leg(room).also { it.main = false; it.up = s.up }
            (s.recv.getOrNull(seat * 3 + 1)?.receiver?.track() as? VideoTrack)?.let { v -> l.remoteVideo = v; v.addSink(l.cam) }
            (s.recv.getOrNull(seat * 3 + 2)?.receiver?.track() as? VideoTrack)?.let { v -> l.remoteScreen = v; v.addSink(l.screen) }
            legs[room] = l
            if (s.up) Video.legUp(room, "server")
        }
        s.seats = seats
    }
    fun sfuRunning() = sfu != null
    private fun sfuDrop() {
        val s = sfu ?: return
        Log.i(TAG, "video: group-call server: connection closed")
        sfu = null
        bwe.remove("sfu"); prev.remove("sfu"); Video.dropDetails("sfu")
        for (fp in s.seats.keys) legs.remove("s:$fp")?.let { dropLeg(it) }
        s.cryptors.forEach { runCatching { it.dispose() } }
        runCatching { s.pc.dispose() }
        runCatching { s.keys.dispose() }
    }
    /** The server connection is up: every seated person's tile is live. */
    private fun sfuUp() {
        val s = sfu ?: return
        s.up = true
        for (fp in s.seats.keys) { legs["s:$fp"]?.up = true; Video.legUp("s:$fp", "server") }
    }

    private fun sdp(room: String, ok: (SessionDescription) -> Unit) = object : SdpObserver {
        override fun onCreateSuccess(d: SessionDescription) = ok(d)
        override fun onSetSuccess() {}
        override fun onCreateFailure(e: String?) { fail(room, IllegalStateException(e)) }
        override fun onSetFailure(e: String?) { fail(room, IllegalStateException(e)) }
    }
    private fun done(room: String, ok: () -> Unit) = object : SdpObserver {
        override fun onCreateSuccess(d: SessionDescription) {}
        override fun onSetSuccess() = ok()
        override fun onCreateFailure(e: String?) { fail(room, IllegalStateException(e)) }
        override fun onSetFailure(e: String?) { fail(room, IllegalStateException(e)) }
    }
}
