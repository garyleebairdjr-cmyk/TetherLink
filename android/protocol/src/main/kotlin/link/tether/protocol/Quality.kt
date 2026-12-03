package link.tether.protocol

/**
 * How much a call may send, from the Settings, and when to stop sending pictures: the same rules
 * as the computer (desktop/src/adapt.js). On the phone, libwebrtc's own congestion control finds
 * the rate; these are the caps it works under, and the sound-only fallback on top.
 */
object Quality {
    /** What sound needs, bits per second (Opus with packet overhead): it is never paused. */
    const val AUDIO_BPS = 64_000L
    /** Below this much for pictures, the camera pauses (sound continues), if the setting allows. */
    const val PAUSE_BELOW = 120_000L
    /** Pictures start again once this much is there for a few seconds, or on a retry. */
    const val RESUME_AT = 300_000L
    val RESOLUTIONS = listOf(360, 540, 720)
    val FRAME_RATES = listOf(15, 24, 30)
    const val SHARE_FPS = 15

    /** Best camera rate for a picture height (adapt.js camMax). */
    fun camMax(lines: Int, dataSaver: Boolean): Int = when {
        dataSaver -> 300_000
        lines >= 1080 -> 2_500_000
        lines >= 720 -> 1_500_000
        lines >= 540 -> 900_000
        else -> 600_000
    }

    /**
     * What the senders are set to. A shared screen keeps its resolution and gives up pictures per
     * second first (libwebrtc's MAINTAIN_RESOLUTION), so text stays readable on a slow connection.
     */
    data class Limits(val camW: Int, val camH: Int, val camFps: Int, val camMaxBps: Int, val shareFps: Int, val shareMaxBps: Int)

    fun limits(lines: Int, maxFps: Int, dataSaver: Boolean): Limits {
        val h = (if (lines in RESOLUTIONS) lines else 720).let { if (dataSaver) minOf(it, 360) else it }
        val fps = (if (maxFps in FRAME_RATES) maxFps else 30).let { if (dataSaver) minOf(it, 15) else it }
        return Limits(h * 16 / 9, h, fps, camMax(h, dataSaver), if (dataSaver) 5 else SHARE_FPS, if (dataSaver) 500_000 else 2_500_000)
    }

    /**
     * When to stop and restart the camera: [step] with the connection's estimate (bits per second)
     * returns true to send pictures. Paused after [holdMs] below PAUSE_BELOW for pictures; sending
     * again after [holdMs] at RESUME_AT or more, and tried again every [retryMs] (a paused sender
     * has little traffic for the estimate to grow on). Same as adapt.js fallback().
     */
    class Fallback(private val enabled: Boolean = true, private val holdMs: Long = 4000, private val retryMs: Long = 20_000) {
        var sending = true; private set
        private var since: Long? = null
        private var pausedAt = 0L
        fun step(bwe: Long, now: Long): Boolean {
            if (!enabled) return sending
            val video = bwe - AUDIO_BPS
            if (sending) {
                if (video < PAUSE_BELOW) {
                    val s = since ?: now.also { since = it }
                    if (now - s >= holdMs) { sending = false; since = null; pausedAt = now }
                } else since = null
            } else {
                if (video >= RESUME_AT) {
                    val s = since ?: now.also { since = it }
                    if (now - s >= holdMs) { sending = true; since = null }
                } else since = null
                if (!sending && now - pausedAt >= retryMs) { sending = true; since = null }
            }
            return sending
        }
    }
}

/**
 * "Call details": the numbers of one connection in words (the computer's desktop/src/details.js,
 * same labels). Built from libwebrtc's statistics; nothing is logged or stored.
 */
object CallDetails {
    data class Pic(val w: Int, val h: Int, val fps: Double)
    data class Snapshot(
        /** "lan", "internet", "relay" or "server"; null while connecting. */
        val path: String? = null,
        /** The relay's address as shown: already redacted with [redact]. */
        val relay: String? = null,
        val rttMs: Int? = null,
        val lossIn: Double? = null,
        val lossOut: Double? = null,
        val jitterMs: Double? = null,
        val sendKbps: Double? = null,
        val recvKbps: Double? = null,
        val allowKbps: Double? = null,
        val myCam: Pic? = null,
        val myShare: Pic? = null,
        val theirCam: Pic? = null,
        val theirShare: Pic? = null,
        val camPaused: Boolean = false,
        /** "hardware" or "software" (libwebrtc's encoder for the camera), null if unknown. */
        val encoder: String? = null,
        val frameE2ee: Boolean = false,
    )

    private val PATHS = mapOf("lan" to "Your local network, directly", "internet" to "The internet, directly",
        "relay" to "Through a relay", "server" to "Through the group-call server")

    private fun pct(f: Double?) = if (f == null) "–" else if (f < 0.1) "%.1f%%".format(f * 100) else "%.0f%%".format(f * 100)
    private fun kbit(k: Double?) = when { k == null -> "–"; k >= 1000 -> "%.1f Mbit/s".format(k / 1000); else -> "${Math.round(k)} kbit/s" }
    private fun pic(p: Pic?) = if (p == null || p.w == 0) "none" else "${p.w}×${p.h}, ${if (p.fps % 1.0 == 0.0) p.fps.toInt().toString() else "%.1f".format(p.fps)} per second"

    fun lines(s: Snapshot): List<Pair<String, String>> = listOf(
        "Connection" to ((PATHS[s.path] ?: "Connecting") + if (s.path == "relay" && s.relay != null) " (${s.relay})" else ""),
        "Round trip" to (s.rttMs?.let { "$it ms" } ?: "–"),
        "Packets lost" to "coming in ${pct(s.lossIn)}, going out ${pct(s.lossOut)}",
        "Jitter" to (s.jitterMs?.let { "%.1f ms".format(it) } ?: "–"),
        "Sending" to "${kbit(s.sendKbps)} (the connection allows ${kbit(s.allowKbps)})",
        "Receiving" to kbit(s.recvKbps),
        "Your camera" to (if (s.camPaused) "paused: too slow for pictures, sound continues" else pic(s.myCam)),
        "Your shared screen" to pic(s.myShare),
        "Their camera" to pic(s.theirCam),
        "Their shared screen" to pic(s.theirShare),
        "Codecs" to "VP8 pictures, Opus sound" + (s.encoder?.let { "; $it encoder" } ?: ""),
        "Encryption" to if (s.path == "server" || s.frameE2ee)
            "On: DTLS-SRTP to the server, and each picture and sound end to end with the call’s key"
            else "On: DTLS-SRTP end to end, checked against your contact’s identity",
    )

    /**
     * An address as Call details may show it, as the computer does (rtc.rs redact): an IPv4
     * address keeps its first two numbers (203.0.x.x:3478), an IPv6 address its first two groups
     * (2001:db8:…:3478). Anything that is not an IP address: "hidden".
     */
    fun redact(ip: String, port: Int?): String {
        val p = port?.let { ":$it" } ?: ""
        Regex("""^(\d{1,3})\.(\d{1,3})\.\d{1,3}\.\d{1,3}$""").find(ip)?.let { return "${it.groupValues[1].toInt()}.${it.groupValues[2].toInt()}.x.x$p" }
        val bare = ip.removePrefix("[").removeSuffix("]").substringBefore('%')
        if (bare.count { it == ':' } >= 2 && bare.all { it.isLetterOrDigit() || it == ':' || it == '.' }) {
            val g = runCatching { java.net.InetAddress.getByName(bare) as? java.net.Inet6Address }.getOrNull()?.address ?: return "hidden"
            fun seg(i: Int) = Integer.toHexString(((g[i].toInt() and 0xff) shl 8) or (g[i + 1].toInt() and 0xff))
            return "${seg(0)}:${seg(2)}:…$p"
        }
        return "hidden"
    }
}
