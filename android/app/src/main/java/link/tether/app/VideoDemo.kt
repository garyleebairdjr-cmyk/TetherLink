package link.tether.app

import android.app.Activity
import android.content.pm.ApplicationInfo
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.Typeface
import kotlinx.serialization.json.*
import link.tether.protocol.CallDetails
import link.tether.protocol.str
import org.webrtc.JavaI420Buffer
import org.webrtc.VideoFrame
import org.webrtc.VideoSink
import org.webrtc.YuvHelper
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.concurrent.thread
import kotlin.math.sin

/**
 * Video calls in demo mode, for screenshots (debug builds only): fictional contacts and calls from
 * demo/fixture.json, and pictures drawn here (a person, a fictional computer screen). Nothing uses
 * the camera, the microphone, the network or the real screen. Start a scene with
 *
 *     adb shell am start -S -n link.tether.app/.MainActivity --es demo video-call
 *
 * (the main screen passes it on to the video screen it belongs to).
 *
 * VideoActivity scenes: video-contacts, video-quality. VideoCallActivity scenes: video-incoming,
 * video-call, video-details, video-their-share, video-sharing, video-group, video-waiting, video-invite.
 */
object VideoDemo {
    @Volatile var scene: String? = null; private set
    val on get() = scene != null
    /** What the screens open with in a scene: a sheet of the group call, Call details, Picture quality. */
    val sheet get() = when (scene) { "video-waiting", "video-invite" -> "people"; else -> "" }
    val details get() = scene == "video-details"
    val quality get() = scene == "video-quality"
    var invite: String? = null; private set
    private var drawing: Thread? = null

    /** True when the activity was started in a video demo scene; the real call service is not started then. */
    fun start(a: Activity): Boolean {
        val s = a.intent?.getStringExtra("demo")?.takeIf { it.startsWith("video-") } ?: return on
        if (a.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE == 0) return false
        val f = Json.parseToJsonElement(a.assets.open("fixture.json").bufferedReader().use { it.readText() }).jsonObject
        val v = f["video"]!!.jsonObject
        scene = s
        VideoQuality.load(a.applicationContext)
        NetVideo.load(a.applicationContext)
        val contacts = v["contacts"]!!.jsonArray.map { it.jsonObject }
        fun name(fp: String) = contacts.firstOrNull { it.str("fp") == fp }?.str("name") ?: v["group"]!!.jsonObject["waiting"]!!.jsonObject.str("name")
        Video.contacts.clear()
        Video.contacts.addAll(contacts.map { c -> buildJsonObject {
            put("fp", c.str("fp")); put("name", c.str("name")); put("short", c.str("short")); put("verified", c["verified"]!!)
            put("safety", v.str("safety").replace(" ", "")); put("linked", c["linked"]!!)
        } }.sortedBy { it.str("name") })
        invite = if (s == "video-invite") v.str("invite") else null
        val c = v["call"]!!.jsonObject
        val with = c.str("with")
        val since = System.currentTimeMillis() - c["secs"]!!.jsonPrimitive.long * 1000
        Video.call.value = null; Video.incoming.value = null; Video.conf.value = null; Video.legs.clear(); Video.details.clear()
        val call = VCall(room = "demo-room", fp = with, name = name(with), kind = "video", outgoing = false, phase = "connected",
            words = "Connected", since = since, path = "Connected over your Wi-Fi")
        fun pic(k: String) = c[k]!!.jsonObject.let { CallDetails.Pic(it.int("w"), it.int("h"), it["fps"]!!.jsonPrimitive.double) }
        val st = c["stats"]!!.jsonObject
        when (s) {
            "video-incoming" -> Video.incoming.value = call.copy(phase = "ringing", words = "", since = 0)
            "video-call", "video-details", "video-their-share", "video-sharing" -> {
                Video.call.value = call.copy(
                    path = if (s == "video-details") "Connected through a relay" else call.path,
                    remoteShare = if (s == "video-their-share") "on" else "none", share = if (s == "video-sharing") "on" else "off")
                Video.details["demo-room"] = CallDetails.Snapshot(path = if (s == "video-details") "relay" else "lan",
                    relay = if (s == "video-details") CallDetails.redact("203.0.113.7", 3478) else null,
                    rttMs = st.int("rttMs"), lossIn = st["lossIn"]!!.jsonPrimitive.double, lossOut = st["lossOut"]!!.jsonPrimitive.double,
                    jitterMs = 4.0, sendKbps = 1490.0, recvKbps = 1418.0, allowKbps = st["bweKbps"]!!.jsonPrimitive.double,
                    myCam = CallDetails.Pic(540, 960, 24.0), theirCam = pic("theirs"), theirShare = if (s == "video-their-share") pic("myShare") else null,
                    encoder = "hardware")
            }
            "video-group", "video-waiting", "video-invite" -> {
                val g = v["group"]!!.jsonObject
                val members = g["members"]!!.jsonArray.map { it.jsonPrimitive.content }
                Video.conf.value = buildJsonObject {
                    put("me", "me"); put("isHost", true); put("waitingRoom", true); put("mode", "mesh")
                    putJsonArray("members") {
                        addJsonObject { put("fp", "me"); put("name", "Demo Phone"); put("me", true); put("host", true) }
                        members.forEach { fp -> addJsonObject { put("fp", fp); put("name", name(fp)); if (fp == g.str("guest")) put("guest", true) } }
                    }
                    putJsonArray("waiting") { if (s != "video-group") add(g["waiting"]!!) }
                }
                members.forEachIndexed { i, fp ->
                    Video.legs["demo-leg-$i"] = GLeg(room = "demo-leg-$i", fp = fp, connected = true, mic = fp != g.str("muted"))
                    CallEngine.demoLeg("demo-leg-$i")
                }
                Video.call.value = call.copy(room = "", fp = "", name = "Group call", group = true)
            }
        }
        if (s != "video-contacts" && s != "video-quality") draw(a)
        return true
    }

    /** Drawn pictures into the call screen's views, 15 a second, while the demo runs. */
    private fun draw(a: Activity) {
        CallEngine.demoStart(a.applicationContext)
        if (drawing != null) return
        val t0 = System.nanoTime()
        drawing = thread(name = "tl-demo-video", isDaemon = true) {
            val targets = mutableListOf<Triple<VideoSink, (Canvas, Int, Int, Double) -> Unit, Pair<Int, Int>>>()
            val c = Video.call.value
            targets += Triple(CallEngine.localSink, { cv, w, h, t -> person(cv, w, h, t, 280) }, 360 to 640)
            if (c?.group == true) Video.legs.values.forEachIndexed { i, l ->
                CallEngine.leg(l.room)?.let { leg -> targets += Triple(leg.cam, { cv, w, h, t -> person(cv, w, h, t, listOf(200, 140, 30)[i % 3]) }, 640 to 360) }
            } else {
                // The other side holds a phone, so its picture stands upright.
                targets += Triple(CallEngine.remoteSink, { cv, w, h, t -> person(cv, w, h, t, 200) }, 360 to 640)
                if (c?.remoteShare == "on") targets += Triple(CallEngine.screenSink, { cv, w, h, t -> desktop(cv, w, h, t) }, 1280 to 720)
            }
            val bitmaps = targets.map { (_, _, s) -> Bitmap.createBitmap(s.first, s.second, Bitmap.Config.ARGB_8888) }
            val bufs = targets.map { (_, _, s) -> ByteBuffer.allocateDirect(s.first * s.second * 4).order(ByteOrder.nativeOrder()) }
            while (on) {
                val t = (System.nanoTime() - t0) / 1e9
                targets.forEachIndexed { i, (sink, paint, size) ->
                    val (w, h) = size
                    val bm = bitmaps[i]
                    paint(Canvas(bm), w, h, t)
                    val src = bufs[i]; src.rewind(); bm.copyPixelsToBuffer(src); src.rewind()
                    val yuv = JavaI420Buffer.allocate(w, h)
                    // Android's ARGB_8888 is R, G, B, A in memory: libyuv calls that ABGR.
                    YuvHelper.ABGRToI420(src, w * 4, yuv.dataY, yuv.strideY, yuv.dataU, yuv.strideU, yuv.dataV, yuv.strideV, w, h)
                    val frame = VideoFrame(yuv, 0, System.nanoTime())
                    sink.onFrame(frame)
                    frame.release()
                }
                Thread.sleep(66)
            }
        }
    }

    private val p = Paint(Paint.ANTI_ALIAS_FLAG)
    private fun hsl(h: Int, s: Float, l: Float) = androidx.core.graphics.ColorUtils.HSLToColor(floatArrayOf(h.toFloat(), s, l))

    /** A drawn person, as on the computer (desktop/src/demo/video-demo.js). */
    private fun person(c: Canvas, w: Int, h: Int, t: Double, hue: Int) {
        p.shader = LinearGradient(0f, 0f, 0f, h.toFloat(), hsl(hue, .45f, .78f), hsl(hue, .35f, .52f), Shader.TileMode.CLAMP)
        c.drawRect(0f, 0f, w.toFloat(), h.toFloat(), p); p.shader = null
        p.color = hsl(hue, .3f, .88f); p.alpha = 180; c.drawRect(w * .06f, h * .12f, w * .28f, h * .42f, p); p.alpha = 255
        val m = minOf(w, h).toFloat()
        val x = w / 2f + (sin(t * .9) * w * .02).toFloat(); val y = h * .62f + (sin(t * 1.7) * h * .008).toFloat(); val r = m * .17f
        p.color = hsl((hue + 180) % 360, .4f, .35f); c.drawOval(RectF(x - r * 2.1f, y + r * .8f, x + r * 2.1f, y + r * 3.8f), p)
        p.color = hsl(28, .45f, .7f); c.drawCircle(x, y - r * .2f, r, p)
        p.color = hsl(25, .3f, .25f); c.drawCircle(x - r * .35f, y - r * .3f, r * .09f, p); c.drawCircle(x + r * .35f, y - r * .3f, r * .09f, p)
        p.style = Paint.Style.STROKE; p.strokeWidth = r * .06f
        c.drawArc(RectF(x - r * .4f, y - r * .45f, x + r * .4f, y + r * .35f), 36f, 108f, false, p); p.style = Paint.Style.FILL
        p.color = Color.argb(136, 255, 255, 255); val bx = ((t * .25) % 1 * w).toFloat(); c.drawRect(bx, h - 6f, bx + w * .08f, h.toFloat(), p)
    }

    /** A fictional computer screen: a text document beside a small chart, as on the computer. */
    private fun desktop(c: Canvas, w: Int, h: Int, t: Double) {
        p.color = Color.rgb(0xdf, 0xe4, 0xee); c.drawRect(0f, 0f, w.toFloat(), h.toFloat(), p)
        p.color = Color.WHITE; c.drawRect(w * .05f, h * .06f, w * .6f, h * .94f, p)
        p.color = Color.rgb(0x26, 0x32, 0x4d); c.drawRect(w * .05f, h * .06f, w * .6f, h * .06f + 38f, p)
        p.color = Color.WHITE; p.textSize = 20f; p.typeface = Typeface.DEFAULT_BOLD; c.drawText("Garden plan.txt", w * .07f, h * .06f + 26f, p)
        p.color = Color.rgb(0x1b, 0x20, 0x30); p.textSize = 22f; p.typeface = Typeface.DEFAULT
        listOf("Bed 1: tomatoes, basil", "Bed 2: beans, peas", "Bed 3: squash", "Bed 4: herbs", "", "Water: mornings, twice a week", "Compost: turn on Sundays")
            .forEachIndexed { i, l -> c.drawText(l, w * .08f, h * .06f + 84f + i * 38f, p) }
        p.color = Color.WHITE; c.drawRect(w * .64f, h * .06f, w * .95f, h * .56f, p)
        listOf(.5f, .8f, .35f, .65f).forEachIndexed { i, v -> p.color = hsl(150 + i * 30, .5f, .5f); val bh = v * h * .36f
            c.drawRect(w * .67f + i * w * .07f, h * .5f - bh, w * .72f + i * w * .07f, h * .5f, p) }
        p.color = Color.rgb(0x26, 0x32, 0x4d); val mx = w * .3f + (sin(t) * 30).toFloat()
        c.drawPath(android.graphics.Path().apply { moveTo(mx, h * .7f); lineTo(mx + 14f, h * .7f + 32f); lineTo(mx, h * .7f + 26f); close() }, p)
    }
}

private fun JsonObject.int(k: String) = this[k]!!.jsonPrimitive.int
