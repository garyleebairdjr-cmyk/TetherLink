package link.tether.app

import android.content.Context
import android.content.Intent
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.util.Log
import org.webrtc.*
import org.webrtc.audio.JavaAudioDeviceModule
import java.util.concurrent.Executors
import kotlin.concurrent.thread

/**
 * The media of a video call on Android: libwebrtc (camera, the phone's echo canceller, Opus, VP8,
 * DTLS-SRTP). The offer and answer go through [Video.peers], which binds their DTLS fingerprints to
 * the paired identities. All candidates are gathered before the description is sent, as the
 * desktop does, so no candidates trickle.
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

    private fun ensureFactory(c: Context): PeerConnectionFactory {
        factory?.let { return it }
        PeerConnectionFactory.initialize(PeerConnectionFactory.InitializationOptions.builder(c.applicationContext).createInitializationOptions())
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
            p.createOffer(sdp { o -> p.setLocalDescription(done { gathered(p) { Video.peers?.sendSdp(room, it) } }, o) }, MediaConstraints())
        } catch (e: Exception) { fail(e) }
    }
    /** Callee: the offer arrived after we answered. */
    fun answer(c: Context, call: VCall, sdp: String) = worker.execute {
        try {
            val p = setup(c, call)
            p.setRemoteDescription(done {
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
        val cfg = PeerConnection.RTCConfiguration(emptyList()).apply {
            sdpSemantics = PeerConnection.SdpSemantics.UNIFIED_PLAN
            bundlePolicy = PeerConnection.BundlePolicy.MAXBUNDLE
            rtcpMuxPolicy = PeerConnection.RtcpMuxPolicy.REQUIRE
            continualGatheringPolicy = PeerConnection.ContinualGatheringPolicy.GATHER_ONCE
            // Local addresses only: calls go directly between devices on reachable networks.
            candidateNetworkPolicy = PeerConnection.CandidateNetworkPolicy.ALL
        }
        val p = f.createPeerConnection(cfg, observer) ?: throw IllegalStateException("no peer connection")
        pc = p
        audioOn(c, call.kind == "video")
        localAudio = f.createAudioTrack("tl-a", f.createAudioSource(MediaConstraints())).also { p.addTrack(it, listOf("tl")) }
        if (call.kind == "video") startCamera(c, f, p) else camOn = false
        app?.let { c2 -> runCatching { c2.startForegroundService(Intent(c2, VideoCallService::class.java)) } }
        return p
    }
    private fun startCamera(c: Context, f: PeerConnectionFactory, p: PeerConnection) {
        val en = Camera2Enumerator(c)
        val name = en.deviceNames.firstOrNull { en.isFrontFacing(it) } ?: en.deviceNames.firstOrNull()
        if (name == null || c.checkSelfPermission(android.Manifest.permission.CAMERA) != android.content.pm.PackageManager.PERMISSION_GRANTED) {
            camOn = false
            // Still send a video track's place, so the other side's offer and ours line up.
            p.addTransceiver(MediaStreamTrack.MediaType.MEDIA_TYPE_VIDEO, RtpTransceiver.RtpTransceiverInit(RtpTransceiver.RtpTransceiverDirection.RECV_ONLY))
            return
        }
        front = en.isFrontFacing(name)
        val cap = en.createCapturer(name, null)
        val h = SurfaceTextureHelper.create("tl-camera", egl!!.eglBaseContext)
        val src = f.createVideoSource(false)
        cap.initialize(h, c.applicationContext, src.capturerObserver)
        cap.startCapture(1280, 720, 30)
        capturer = cap; helper = h; videoSource = src
        localVideo = f.createVideoTrack("tl-v", src).also { it.addSink(localSink); p.addTrack(it, listOf("tl")) }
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
                PeerConnection.IceConnectionState.CONNECTED, PeerConnection.IceConnectionState.COMPLETED -> { Video.connected("Connected directly"); Video.reconnecting(false) }
                PeerConnection.IceConnectionState.DISCONNECTED -> Video.reconnecting(true)
                PeerConnection.IceConnectionState.FAILED -> { Video.say("The connection was lost."); Video.hangUp() }
                else -> {}
            }
        }
        override fun onTrack(t: RtpTransceiver) {
            (t.receiver.track() as? VideoTrack)?.let { remoteVideo = it; it.addSink(remoteSink) }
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

    fun stop() = worker.execute {
        val p = pc ?: return@execute
        pc = null
        runCatching { capturer?.stopCapture() }
        capturer?.dispose(); capturer = null
        localVideo?.removeSink(localSink); remoteVideo?.removeSink(remoteSink)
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
