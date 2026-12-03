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
 */
object CallEngine {
    private const val TAG = "TetherLink"
    private val worker = Executors.newSingleThreadExecutor { Thread(it, "tl-video-engine") }
    private var factory: PeerConnectionFactory? = null
    var egl: EglBase? = null; private set
    private var pc: PeerConnection? = null
    private var capturer: CameraVideoCapturer? = null
    private var helper: SurfaceTextureHelper? = null
    private var videoSource: VideoSource? = null
    private var localVideo: VideoTrack? = null
    private var localAudio: AudioTrack? = null
    private var remoteVideo: VideoTrack? = null
    private var remoteScreen: VideoTrack? = null
    private var screenTx: RtpTransceiver? = null
    /** The screen line's mid, from the offer (the answerer hears tracks before it attaches). */
    private var offerScreenMid: String? = null
    // The screen being shared: only between a granted consent and Stop.
    private var screenCap: ScreenCapturerAndroid? = null
    private var screenHelper: SurfaceTextureHelper? = null
    private var screenSource: VideoSource? = null
    private var screenTrack: VideoTrack? = null
    private var displays: DisplayManager.DisplayListener? = null
    @Volatile var sharing = false; private set
    private var app: Context? = null
    private var room = ""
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

    /** Caller: the other side picked up. */
    fun offer(c: Context, call: VCall) = worker.execute {
        try {
            val p = setup(c, call)
            for (k in listOf(MediaStreamTrack.MediaType.MEDIA_TYPE_AUDIO, MediaStreamTrack.MediaType.MEDIA_TYPE_VIDEO, MediaStreamTrack.MediaType.MEDIA_TYPE_VIDEO))
                p.addTransceiver(k, RtpTransceiver.RtpTransceiverInit(RtpTransceiver.RtpTransceiverDirection.SEND_RECV))
            attach(p)
            p.createOffer(sdp { o -> p.setLocalDescription(done { gathered(p) { Video.peers?.sendSdp(room, it) } }, o) }, MediaConstraints())
        } catch (e: Exception) { fail(e) }
    }
    /** Callee: the offer arrived after we answered. */
    fun answer(c: Context, call: VCall, sdp: String) = worker.execute {
        try {
            val p = setup(c, call)
            offerScreenMid = screenMidOf(sdp)
            p.setRemoteDescription(done {
                attach(p)
                p.createAnswer(sdp { a -> p.setLocalDescription(done { gathered(p) { Video.peers?.sendSdp(room, it) } }, a) }, MediaConstraints())
            }, SessionDescription(SessionDescription.Type.OFFER, sdp))
        } catch (e: Exception) { fail(e) }
    }
    fun remoteAnswer(sdp: String) = worker.execute { pc?.setRemoteDescription(done {}, SessionDescription(SessionDescription.Type.ANSWER, sdp)) }

    private fun fail(e: Exception) {
        Log.w(TAG, "video: the call could not start: ${e.message}")
        Video.say("The call could not connect.")
        Video.hangUp()
    }

    private fun setup(c: Context, call: VCall): PeerConnection {
        pc?.let { return it }
        app = c.applicationContext
        room = call.room
        val f = ensureFactory(c)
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
        val p = f.createPeerConnection(cfg, observer) ?: throw IllegalStateException("no peer connection")
        pc = p
        audioOn(c, call.kind == "video")
        localAudio = f.createAudioTrack("tl-a", f.createAudioSource(MediaConstraints()))
        if (call.kind == "video") startCamera(c, f) else camOn = false
        app?.let { c2 -> runCatching { c2.startForegroundService(Intent(c2, VideoCallService::class.java)) } }
        return p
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
    private fun attach(p: PeerConnection) {
        val ts = p.transceivers
        val audio = ts.firstOrNull { it.mediaType == MediaStreamTrack.MediaType.MEDIA_TYPE_AUDIO }
        val vids = ts.filter { it.mediaType == MediaStreamTrack.MediaType.MEDIA_TYPE_VIDEO }
        (listOfNotNull(audio) + vids.take(2)).forEach { it.setDirection(RtpTransceiver.RtpTransceiverDirection.SEND_RECV) }
        audio?.sender?.setTrack(localAudio, false)
        vids.getOrNull(0)?.sender?.setTrack(localVideo, false)
        screenTx = vids.getOrNull(1)
    }
    private fun isScreen(t: RtpTransceiver): Boolean {
        val mid = t.mid ?: return false
        return mid == (runCatching { screenTx?.mid }.getOrNull() ?: offerScreenMid)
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
        cap.startCapture(1280, 720, 30)
        capturer = cap; helper = h; videoSource = src
        localVideo = f.createVideoTrack("tl-v", src).also { it.addSink(localSink) }
        camOn = true
    }
    /** Waits until every local candidate is in the description, then hands it over. */
    private fun gathered(p: PeerConnection, send: (String) -> Unit) {
        thread {
            val end = System.currentTimeMillis() + 3000
            while (p.iceGatheringState() != PeerConnection.IceGatheringState.COMPLETE && System.currentTimeMillis() < end) Thread.sleep(20)
            val d = p.localDescription?.description ?: return@thread
            try { send(d) } catch (e: Exception) { fail(e) }
        }
    }

    private val observer = object : PeerConnection.Observer {
        override fun onIceConnectionChange(s: PeerConnection.IceConnectionState) {
            when (s) {
                PeerConnection.IceConnectionState.CONNECTED, PeerConnection.IceConnectionState.COMPLETED -> {
                    val p = pc
                    if (p == null) Video.connected(null) else p.getStats { r ->
                        val path = runCatching { NetVideo.pathOf(r) }.getOrNull()
                        Log.i(TAG, "video: connected, path ${path ?: "unknown"}")
                        Video.connected(path); Video.reconnecting(false)
                    }
                }
                PeerConnection.IceConnectionState.DISCONNECTED -> Video.reconnecting(true)
                PeerConnection.IceConnectionState.FAILED -> { Video.say("The connection was lost."); Video.hangUp() }
                else -> {}
            }
        }
        override fun onTrack(t: RtpTransceiver) {
            val v = t.receiver.track() as? VideoTrack ?: return
            if (isScreen(t)) { remoteScreen = v; v.addSink(screenSink) } else { remoteVideo = v; v.addSink(remoteSink) }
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
        if (on) cap.startCapture(1280, 720, 30) else runCatching { cap.stopCapture() }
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
        val f = factory; val tx = screenTx; val e = egl
        if (f == null || tx == null || e == null || pc == null || sharing) { done(false); return@execute }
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
            tx.sender.setTrack(track, false)
            tx.sender.parameters?.let { p ->
                p.degradationPreference = RtpParameters.DegradationPreference.MAINTAIN_RESOLUTION
                p.encodings.forEach { it.maxFramerate = fps; it.maxBitrateBps = 2_500_000 }
                tx.sender.setParameters(p)
            }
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
    /** Stops capture and releases the projection and its virtual display at once. */
    fun stopShare(c: Context) { sharing = false; worker.execute { releaseShare(c) } }
    private fun releaseShare(c: Context) {
        sharing = false
        displays?.let { c.getSystemService(DisplayManager::class.java).unregisterDisplayListener(it) }
        displays = null
        runCatching { screenTx?.sender?.setTrack(null, false) }
        runCatching { screenCap?.stopCapture() }
        screenCap?.dispose(); screenCap = null
        screenTrack?.dispose(); screenTrack = null
        screenSource?.dispose(); screenSource = null
        screenHelper?.dispose(); screenHelper = null
    }

    fun stop() = worker.execute {
        val p = pc ?: return@execute
        app?.let { releaseShare(it) }
        pc = null
        runCatching { capturer?.stopCapture() }
        capturer?.dispose(); capturer = null
        localVideo?.removeSink(localSink); remoteVideo?.removeSink(remoteSink); remoteScreen?.removeSink(screenSink)
        screenTx = null; remoteScreen = null; offerScreenMid = null
        p.dispose()
        localVideo = null; localAudio = null; remoteVideo = null
        videoSource?.dispose(); videoSource = null
        helper?.dispose(); helper = null
        micOn = true; camOn = true; held = false
        app?.let { c ->
            val am = c.getSystemService(AudioManager::class.java)
            am.clearCommunicationDevice(); am.mode = oldMode
            c.stopService(Intent(c, VideoCallService::class.java))
        }
    }

    private fun sdp(ok: (SessionDescription) -> Unit) = object : SdpObserver {
        override fun onCreateSuccess(d: SessionDescription) = ok(d)
        override fun onSetSuccess() {}
        override fun onCreateFailure(e: String?) { fail(IllegalStateException(e)) }
        override fun onSetFailure(e: String?) { fail(IllegalStateException(e)) }
    }
    private fun done(ok: () -> Unit) = object : SdpObserver {
        override fun onCreateSuccess(d: SessionDescription) {}
        override fun onSetSuccess() = ok()
        override fun onCreateFailure(e: String?) { fail(IllegalStateException(e)) }
        override fun onSetFailure(e: String?) { fail(IllegalStateException(e)) }
    }
}
