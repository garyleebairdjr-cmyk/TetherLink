package link.tether.app

import android.telecom.CallAudioState
import android.telecom.InCallService

/**
 * Used only to switch a call's speaker. Android gives the phone system's audio choice priority
 * over ordinary apps, so this has to go through the in-call interface. It shows no call screen
 * and works only with the special access "Manage ongoing calls" (see docs/TESTING.md).
 */
@Suppress("DEPRECATION") // The replacement needs API 34.
class CallService : InCallService() {
    private var before = CallAudioState.ROUTE_WIRED_OR_EARPIECE

    override fun onCreate() { super.onCreate(); live = this }
    override fun onDestroy() { if (live === this) live = null; super.onDestroy() }
    override fun onCallAudioStateChanged(s: CallAudioState?) { LinkService.running?.speakerChanged() }

    /** Null until Android reports the first audio state. */
    fun speaker(): Boolean? = callAudioState?.let { it.route == CallAudioState.ROUTE_SPEAKER }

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

    companion object { @Volatile var live: CallService? = null }
}
