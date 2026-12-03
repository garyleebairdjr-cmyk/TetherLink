package link.tether.app

import android.app.Notification
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo

/**
 * Keeps the camera and microphone allowed while a video call goes on with the screen off or the app
 * in the back, and, while this phone shares its screen, runs as a media-projection service with a
 * notification that says so and offers Stop sharing.
 */
class VideoCallService : Service() {
    override fun onBind(i: Intent?) = null
    override fun onStartCommand(i: Intent?, f: Int, id: Int): Int {
        val open = PendingIntent.getActivity(this, 20, Intent(this, VideoCallActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val who = Video.call.value?.name ?: "a contact"
        val share = i?.action == SHARE && Video.consent != null
        val shown = share || CallEngine.sharing
        val b = Notification.Builder(this, Video.CH_CALL).setSmallIcon(R.drawable.ic_link).setContentIntent(open).setOngoing(true)
            .setCategory(Notification.CATEGORY_CALL)
        if (shown) {
            val stop = PendingIntent.getBroadcast(this, 21, Intent(this, VideoCallReceiver::class.java).setAction(VideoCallReceiver.STOP_SHARE), PendingIntent.FLAG_IMMUTABLE)
            b.setContentTitle("Sharing your screen with $who").setContentText("$who can see everything on your screen.")
                .addAction(Notification.Action.Builder(null, "Stop sharing", stop).build())
        } else {
            b.setContentTitle("Call with $who").setContentText("Tap to return to the call")
        }
        // Only the kinds that are allowed right now: Android stops the app for claiming more.
        var type = 0
        if (checkSelfPermission(android.Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) type = type or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
        if (checkSelfPermission(android.Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) type = type or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA
        if (shown) type = type or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION
        try {
            startForeground(3, b.build(), type)
        } catch (_: Exception) {
            if (share) { Video.stopShare("cancelled", "Screen sharing could not start.") } else stopSelf()
            return START_NOT_STICKY
        }
        // Consent first, then this service as a media-projection one, then the capture.
        if (share) Video.beginShare(this)
        return START_NOT_STICKY
    }
    companion object { const val SHARE = "link.tether.app.VIDEO_SHARE" }
}
