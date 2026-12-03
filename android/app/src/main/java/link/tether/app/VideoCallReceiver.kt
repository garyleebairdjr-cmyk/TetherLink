package link.tether.app

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/** Decline from the incoming-call notification, without opening the app. */
class VideoCallReceiver : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) {
        if (i.action == DECLINE) Video.decline()
    }
    companion object { const val DECLINE = "link.tether.app.VIDEO_DECLINE" }
}
