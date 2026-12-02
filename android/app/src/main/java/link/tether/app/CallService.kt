package link.tether.app

import android.os.Handler
import android.os.Looper
import android.telecom.Call
import android.telecom.CallAudioState
import android.telecom.InCallService
import kotlinx.serialization.json.*

/**
 * Speaker, microphone, hold and keypad tones for a call in progress. Android gives the phone
 * system's choices priority over ordinary apps, so this has to go through the in-call interface.
 * It shows no call screen and works only with the special access "Manage ongoing calls"
 * (see docs/TESTING.md).
 */
@Suppress("DEPRECATION") // The replacements need API 34.
class CallService : InCallService() {
    private var before = CallAudioState.ROUTE_WIRED_OR_EARPIECE
    private val handler = Handler(Looper.getMainLooper())
    private val watch = object : Call.Callback() {
        override fun onStateChanged(c: Call, s: Int) = changed()
        override fun onDetailsChanged(c: Call, d: Call.Details) = changed()
    }
    private fun changed() { LinkService.running?.callChanged() }

    override fun onCreate() { super.onCreate(); live = this }
    override fun onDestroy() { if (live === this) live = null; super.onDestroy() }
    override fun onCallAdded(c: Call) { c.registerCallback(watch, handler); changed() }
    override fun onCallRemoved(c: Call) { c.unregisterCallback(watch); changed() }
    override fun onCallAudioStateChanged(s: CallAudioState?) = changed()

    private fun current(): Call? = calls.orEmpty().let { all ->
        all.find { it.state == Call.STATE_ACTIVE } ?: all.find { it.state != Call.STATE_DISCONNECTED && it.state != Call.STATE_RINGING }
    }

    /** What the computer may show and control. Null until Android reports a call. Any thread. */
    fun controls(): JsonObject? {
        val c = current() ?: return null
        val alone = calls.orEmpty().size == 1
        return buildJsonObject {
            put("phase", when (c.state) {
                Call.STATE_ACTIVE -> "active"
                Call.STATE_HOLDING -> "held"
                else -> "dialing"
            })
            put("since", c.details?.connectTimeMillis ?: 0L)
            put("muted", callAudioState?.isMuted == true)
            put("canHold", alone && c.details?.can(Call.Details.CAPABILITY_HOLD) == true)
            val a = callAudioState
            put("route", when (a?.route) {
                CallAudioState.ROUTE_BLUETOOTH -> "bluetooth"
                CallAudioState.ROUTE_SPEAKER -> "speaker"
                CallAudioState.ROUTE_WIRED_HEADSET -> "wired"
                else -> "earpiece"
            })
            put("btAddr", if (a?.route == CallAudioState.ROUTE_BLUETOOTH) a.activeBluetoothDevice?.address.orEmpty() else "")
        }
    }

    /** Null until Android reports the first audio state. */
    fun speaker(): Boolean? = callAudioState?.let { it.route == CallAudioState.ROUTE_SPEAKER }

    // ---- these run on the main thread ----
    fun setSpeaker(on: Boolean) {
        val now = callAudioState ?: return
        if (on) {
            if (now.route != CallAudioState.ROUTE_SPEAKER) before = now.route
            setAudioRoute(CallAudioState.ROUTE_SPEAKER)
        } else {
            // Back to a Bluetooth headset if that was in use and is still there.
            val bt = before == CallAudioState.ROUTE_BLUETOOTH && now.supportedRouteMask and CallAudioState.ROUTE_BLUETOOTH != 0
            setAudioRoute(if (bt) CallAudioState.ROUTE_BLUETOOTH else CallAudioState.ROUTE_WIRED_OR_EARPIECE)
        }
    }
    /** True if the phone can send this call's audio to that Bluetooth device now. */
    fun canUse(addr: String) = callAudioState?.supportedBluetoothDevices.orEmpty().any { it.address.equals(addr, true) }
    fun useBluetooth(addr: String) {
        callAudioState?.supportedBluetoothDevices.orEmpty().find { it.address.equals(addr, true) }?.let(::requestBluetoothAudio)
    }
    fun usePhone() = setAudioRoute(CallAudioState.ROUTE_WIRED_OR_EARPIECE)
    fun setHold(on: Boolean) { current()?.let { if (on) it.hold() else it.unhold() } }
    fun tone(key: Char) {
        val c = current() ?: return
        c.playDtmfTone(key)
        handler.postDelayed({ c.stopDtmfTone() }, 180)
    }

    companion object { @Volatile var live: CallService? = null }
}
