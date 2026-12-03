package link.tether.app

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/** Decline from the incoming-call notification, and Stop sharing from the sharing one, without opening the app. */
class VideoCallReceiver : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) {
        if (i.action == DECLINE) Video.decline()
        if (i.action == STOP_SHARE) Video.stopShare()
    }
    companion object {
        const val DECLINE = "link.tether.app.VIDEO_DECLINE"
        const val STOP_SHARE = "link.tether.app.VIDEO_STOP_SHARE"
    }
}
