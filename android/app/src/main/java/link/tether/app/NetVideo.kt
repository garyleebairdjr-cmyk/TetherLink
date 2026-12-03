package link.tether.app

import android.content.Context
import android.util.Log
import kotlinx.serialization.json.*
import link.tether.protocol.*
import org.webrtc.*
import java.io.File

/**
 * Video calls and the internet: STUN, a TURN relay, a signaling server, local network only.
 * Everything starts empty: no server is used until the user sets one. Kept in the app's private
 * files, which are excluded from every backup (res/xml/no_backup.xml); the TURN user name and
 * password are in a file of their own, readable only by this app, and never logged.
 */
data class NetCfg(
    val stun: List<String> = emptyList(),
    val turn: String = "",
    val signal: String = "",
    val lanOnly: Boolean = false,
    val relayOnly: Boolean = false,
)

object NetVideo {
    private const val TAG = "TetherLink"
    /** The public STUN servers offered by one explicit choice, with who runs them. */
    val PUBLIC_STUN = listOf("stun.nextcloud.com:443" to "Nextcloud GmbH", "stun.cloudflare.com:3478" to "Cloudflare")
    private lateinit var dir: File
    @Volatile var cfg = NetCfg(); private set
    @Volatile private var login: Pair<String, String>? = null

    fun load(c: Context) {
        dir = c.applicationContext.filesDir
        cfg = runCatching {
            val o = Json.parseToJsonElement(File(dir, "video-net.json").readText()).jsonObject
            NetCfg(o.strings("stun"), o.str("turn"), o.str("signal"), o.bool("lanOnly"), o.bool("relayOnly"))
        }.getOrDefault(NetCfg())
        login = runCatching {
            val o = Json.parseToJsonElement(File(dir, "turn-credentials.json").readText()).jsonObject
            o.str("user") to o.str("pass")
        }.getOrNull()
    }
    private fun JsonObject.bool(k: String) = (this[k] as? JsonPrimitive)?.booleanOrNull == true
    private fun write(name: String, text: String) {
        val tmp = File(dir, "$name.new")
        tmp.writeText(text)
        tmp.setReadable(false, false); tmp.setReadable(true, true); tmp.setWritable(false, false); tmp.setWritable(true, true)
        tmp.renameTo(File(dir, name))
    }

    /** Checks and saves; returns words for the user when something is not valid. */
    fun save(n: NetCfg): String? {
        n.stun.firstOrNull { !hostPort(it) }?.let { return "\"$it\" is not a server name or address with an optional :port." }
        if (n.turn.isNotEmpty() && !hostPort(n.turn)) return "The TURN server must be a name or address with an optional :port."
        if (n.signal.isNotEmpty()) try { SignalUrl.parse(n.signal) } catch (e: Exception) { return e.message }
        val v = n.copy(relayOnly = n.relayOnly && n.turn.isNotEmpty() && !n.lanOnly)
        write("video-net.json", buildJsonObject {
            put("stun", JsonArray(v.stun.map { JsonPrimitive(it) })); put("turn", v.turn); put("signal", v.signal)
            put("lanOnly", v.lanOnly); put("relayOnly", v.relayOnly)
        }.toString())
        cfg = v
        apply()
        return null
    }
    /** [pass] null keeps the saved password. */
    fun saveLogin(user: String, pass: String?) {
        val p = pass ?: login?.second ?: ""
        if (user.isEmpty() && p.isEmpty()) { File(dir, "turn-credentials.json").delete(); login = null; return }
        write("turn-credentials.json", buildJsonObject { put("user", user); put("pass", p) }.toString())
        login = user to p
    }
    fun loginUser() = login?.first ?: ""
    fun hasPassword() = !login?.second.isNullOrEmpty()

    /** Tells the call signaling what the settings say. */
    fun apply() {
        val p = Video.peers ?: return
        p.lanOnly = cfg.lanOnly
        p.setSignal(if (cfg.lanOnly || cfg.signal.isEmpty()) null else runCatching { SignalUrl.parse(cfg.signal) }.getOrNull())
    }

    private fun hostPort(s: String) = s.isNotEmpty() && s.length < 256 && s.none { it.isWhitespace() || it == '/' } &&
        s.substringAfterLast(':', "3478").toIntOrNull()?.let { it in 1..65535 } == true

    private fun url(scheme: String, hp: String) = if (hp.substringAfterLast(':', "").toIntOrNull() != null || hp.startsWith("[")) "$scheme:$hp" else "$scheme:$hp:3478"

    /** The ICE servers for a call, from the settings. */
    fun iceServers(c: NetCfg = cfg, stunOnly: Boolean = false, turnOnly: Boolean = false): List<PeerConnection.IceServer> {
        if (c.lanOnly) return emptyList()
        val l = mutableListOf<PeerConnection.IceServer>()
        if (!turnOnly) c.stun.forEach { l.add(PeerConnection.IceServer.builder(url("stun", it)).createIceServer()) }
        if (!stunOnly && c.turn.isNotEmpty()) l.add(PeerConnection.IceServer.builder(url("turn", c.turn) + "?transport=udp")
            .setUsername(login?.first ?: "").setPassword(login?.second ?: "").createIceServer())
        return l
    }

    /**
     * The Settings test buttons, through libwebrtc itself: gathers with only that server and says
     * plainly whether it answered. Runs on the calling thread (not the main one); up to 8 s.
     */
    fun test(c: Context, what: String): Pair<Boolean, String> {
        when (what) {
            "signal" -> return try {
                val ms = Peers.probeSignal(Keys.device(), SignalUrl.parse(cfg.signal))
                true to "Signaling server reachable ($ms ms)."
            } catch (e: Exception) { false to (e.message ?: "The signaling server could not be reached.") }
        }
        val want = if (what == "turn") "relay" else "srflx"
        if (what == "turn" && cfg.turn.isEmpty()) return false to "No TURN server is set."
        if (what == "stun" && cfg.stun.isEmpty()) return false to "No STUN server is set."
        val f = CallEngine.factory(c)
        val found = java.util.concurrent.LinkedBlockingQueue<String>()
        val rc = PeerConnection.RTCConfiguration(iceServers(cfg, stunOnly = what == "stun", turnOnly = what == "turn")).apply {
            sdpSemantics = PeerConnection.SdpSemantics.UNIFIED_PLAN
            if (what == "turn") iceTransportsType = PeerConnection.IceTransportsType.RELAY
        }
        val pc = f.createPeerConnection(rc, object : PeerConnection.Observer {
            override fun onIceCandidate(i: IceCandidate) { if (" typ $want" in i.sdp) found.add(i.sdp) }
            override fun onIceGatheringChange(s: PeerConnection.IceGatheringState) { if (s == PeerConnection.IceGatheringState.COMPLETE) found.add("") }
            override fun onIceCandidateError(e: IceCandidateErrorEvent) { Log.i(TAG, "video: ${what.uppercase()} test: error ${e.errorCode}"); if (e.errorCode == 401) found.add("401") }
            override fun onSignalingChange(s: PeerConnection.SignalingState) {}
            override fun onIceConnectionChange(s: PeerConnection.IceConnectionState) {}
            override fun onIceConnectionReceivingChange(b: Boolean) {}
            override fun onIceCandidatesRemoved(c: Array<out IceCandidate>) {}
            override fun onAddStream(s: MediaStream) {}
            override fun onRemoveStream(s: MediaStream) {}
            override fun onDataChannel(d: DataChannel) {}
            override fun onRenegotiationNeeded() {}
        }) ?: return false to "The test could not start."
        try {
            pc.createDataChannel("t", DataChannel.Init())
            val made = java.util.concurrent.CountDownLatch(1)
            pc.createOffer(object : SdpObserver {
                override fun onCreateSuccess(d: SessionDescription) { pc.setLocalDescription(this, d); made.countDown() }
                override fun onSetSuccess() {}
                override fun onCreateFailure(e: String?) { made.countDown() }
                override fun onSetFailure(e: String?) {}
            }, MediaConstraints())
            made.await(3, java.util.concurrent.TimeUnit.SECONDS)
            val r = found.poll(8, java.util.concurrent.TimeUnit.SECONDS)
            return when {
                r == "401" -> false to "The TURN server refused the user name or password."
                r.isNullOrEmpty() && what == "turn" -> false to "No TURN relay was allocated: the server did not answer over UDP, or refused the login."
                r.isNullOrEmpty() -> false to "No STUN server answered. Check the name and port, and that this network lets UDP out."
                what == "turn" -> true to "TURN relay allocated."
                else -> true to "STUN reached: this phone is seen from the internet."
            }
        } finally { pc.dispose() }
    }

    /** From the selected candidate pair: "relay", "lan" or "internet"; null when unknown yet. */
    fun pathOf(r: RTCStatsReport): String? {
        val s = r.statsMap
        val pair = s.values.firstOrNull { it.type == "transport" }?.members?.get("selectedCandidatePairId")?.let { s[it] }
            ?: s.values.firstOrNull { it.type == "candidate-pair" && it.members["nominated"] == true && it.members["state"] == "succeeded" }
            ?: return null
        val local = s[pair.members["localCandidateId"]] ?: return null
        val remote = s[pair.members["remoteCandidateId"]] ?: return null
        if (local.members["candidateType"] == "relay" || remote.members["candidateType"] == "relay") return "relay"
        val addr = (remote.members["address"] ?: remote.members["ip"])?.toString() ?: return "internet"
        return if (isLocalAddr(if (':' in addr) "[$addr]:1" else "$addr:1")) "lan" else "internet"
    }
    fun pathWords(p: String?) = when (p) {
        "lan" -> "Connected over your Wi-Fi"
        "relay" -> "Connected through a relay"
        "internet" -> "Connected over the internet"
        "server" -> "Connected through the group-call server"
        else -> "Connected"
    }
}
