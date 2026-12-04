package link.tether.app

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import kotlinx.serialization.json.*
import link.tether.protocol.Ui

/** Chats from demo/fixture.json, the same ones the desktop's demo shows. Times are minutes ago. */
object DemoChats {
    private val f get() = Demo.fixture!!
    private val now = System.currentTimeMillis()
    private fun ago(m: Long) = now - m * 60_000
    private fun JsonObject.s(k: String) = this[k]?.jsonPrimitive?.contentOrNull ?: ""

    fun people(): List<Ui.Person> = f["contacts"]!!.jsonArray.flatMap { c ->
        val o = c.jsonObject
        o["phones"]!!.jsonArray.map { p -> Ui.Person(o.s("name"), p.jsonObject.s("value"), p.jsonObject.s("type"), o["id"]!!.jsonPrimitive.long) }
    }
    private fun nameFor(n: String) = people().firstOrNull { Ui.numberKey(it.number) == Ui.numberKey(n) }?.name ?: n

    fun threads(): List<ChatThread> = f["threads"]!!.jsonArray.map { t ->
        val o = t.jsonObject
        val ms = messages(o["id"]!!.jsonPrimitive.long)
        val last = ms.last()
        ChatThread(o["id"]!!.jsonPrimitive.long, last.date, o.s("title"), o["addresses"]!!.jsonArray.map { it.jsonPrimitive.content },
            o["group"]!!.jsonPrimitive.boolean, last.body.ifEmpty { "Picture" }, o["unread"]!!.jsonPrimitive.int, o["sms"]!!.jsonPrimitive.boolean,
            o["members"]?.jsonArray?.map { it.jsonPrimitive.content } ?: emptyList())
    }.sortedByDescending { it.date }

    fun route(thread: Long) = f["threads"]!!.jsonArray.any { it.jsonObject["id"]!!.jsonPrimitive.long == thread && it.jsonObject["route"]?.jsonPrimitive?.boolean == true }

    fun messages(thread: Long): List<ChatMsg> {
        val t = f["threads"]!!.jsonArray.map { it.jsonObject }.first { it["id"]!!.jsonPrimitive.long == thread }
        val group = t["group"]!!.jsonPrimitive.boolean
        val rcs = t["rcs"]?.jsonPrimitive?.boolean == true
        return t["messages"]!!.jsonArray.mapIndexed { i, m ->
            val o = m.jsonObject
            val out = o["out"]!!.jsonPrimitive.boolean
            val image = o["image"]?.jsonPrimitive?.boolean == true
            val id = thread * 100 + i
            ChatMsg(if (image || group || rcs) "mms" else "sms", id, ago(o["ago"]!!.jsonPrimitive.long), out,
                if (out) "" else nameFor(o["sender"]?.jsonPrimitive?.content ?: t["addresses"]!!.jsonArray[0].jsonPrimitive.content),
                o.s("body"), rcs, true, "", if (image) listOf(ChatPart(id, "image/png", "trail-view.png")) else emptyList())
        }
    }

    /** A message that could not be confirmed, as in the desktop's demo. */
    fun pending(): List<Pending> = f["threads"]!!.jsonArray.mapNotNull { t ->
        val p = t.jsonObject["problem"]?.jsonObject ?: return@mapNotNull null
        Pending(-t.jsonObject["id"]!!.jsonPrimitive.long, t.jsonObject["id"]!!.jsonPrimitive.long, p.s("text"), p.s("state"), p.s("error"), ago(p["ago"]!!.jsonPrimitive.long))
    }

    /** A drawn landscape (demo/landscape.svg's idea): sky, sun, two hills. */
    fun picture(px: Int): Bitmap {
        val w = minOf(px, 960); val h = w * 3 / 4
        val b = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        val c = Canvas(b); val p = Paint(Paint.ANTI_ALIAS_FLAG)
        p.shader = android.graphics.LinearGradient(0f, 0f, 0f, h.toFloat(), 0xFF8EC5FF.toInt(), 0xFFE7F2FF.toInt(), android.graphics.Shader.TileMode.CLAMP)
        c.drawRect(0f, 0f, w.toFloat(), h.toFloat(), p); p.shader = null
        p.color = 0xFFFFD25E.toInt(); c.drawCircle(w * .75f, h * .28f, h * .1f, p)
        p.color = 0xFF5E9E6E.toInt(); c.drawPath(Path().apply { moveTo(0f, h * .7f); quadTo(w * .3f, h * .35f, w * .65f, h * .72f); lineTo(w.toFloat(), h.toFloat()); lineTo(0f, h.toFloat()); close() }, p)
        p.color = 0xFF3F7A52.toInt(); c.drawPath(Path().apply { moveTo(w * .35f, h.toFloat()); quadTo(w * .75f, h * .45f, w.toFloat(), h * .7f); lineTo(w.toFloat(), h.toFloat()); close() }, p)
        return b
    }
}
