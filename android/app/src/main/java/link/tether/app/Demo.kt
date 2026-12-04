package link.tether.app

import android.app.Activity
import android.content.pm.ApplicationInfo
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import java.util.concurrent.CompletableFuture

/**
 * Demo mode, for screenshots: the screen shows a fictional computer from demo/fixture.json, and
 * nothing real starts (no connection, no Bluetooth, no reading the phone). Debug builds only; the
 * fixture is packed into debug builds alone. Start it with
 *
 *     adb shell am start -S -n link.tether.app/.MainActivity --es demo <scene>
 *
 * Settings scenes: unpaired, unpaired-bt, code, connected, setup, unpair. Tab scenes: chats,
 * chats-unread, chats-select, chat, chat-picture, chat-group, chat-rcs, chat-new, calls, calls-missed,
 * calls-dial, contacts, contact, contact-edit, contact-new, contacts-duplicates, notifs, notifs-rule,
 * notifs-rules, notifs-history (see [Home]).
 */
object Demo {
    @Volatile var scene: String? = null
        private set
    var computer = "Demo Laptop"
        private set
    var code = "000000"
        private set
    /** demo/fixture.json, for the Chats, Calls, Contacts and Notifications tabs. */
    var fixture: kotlinx.serialization.json.JsonObject? = null
        private set

    val on get() = scene != null

    fun start(a: Activity) {
        val s = a.intent?.getStringExtra("demo") ?: return
        if (a.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE == 0) return
        runCatching {
            val f = Json.parseToJsonElement(a.assets.open("fixture.json").bufferedReader().use { it.readText() }).jsonObject
            fixture = f
            computer = f["computer"]!!.jsonObject["name"]!!.jsonPrimitive.content
            code = f["pairCode"]!!.jsonPrimitive.content
        }
        scene = s
        // Each scene starts from the fixture as it is: nothing read or hidden in an earlier scene.
        a.getSharedPreferences("chats-demo", android.content.Context.MODE_PRIVATE).edit().clear().commit()
        PeopleData.forgetDemo()
        NotifCenter.reset()
    }

    /** Scenes of the old main screen, which is now Settings. */
    val settings get() = scene in setOf("unpaired", "unpaired-bt", "code", "connected", "setup", "unpair")
    val paired get() = scene !in setOf("unpaired", "unpaired-bt", "code")
    val connected get() = paired
    /** Every permission and switch is on, except in the setup scene. */
    val allowed get() = scene != "setup"
    /** Computers paired by Bluetooth that the phone lists. */
    val computers get() = if (scene == "unpaired-bt") listOf(computer) else emptyList()
    val state get() = "Connected to $computer"
    fun ask(): Triple<String, String, CompletableFuture<Boolean>>? = if (scene == "code") Triple(computer, code, CompletableFuture()) else null
}
