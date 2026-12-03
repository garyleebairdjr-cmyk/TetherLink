package link.tether.app

import android.app.Notification
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo

/** Keeps the camera and microphone allowed while a video call goes on with the screen off or the app in the back. */
class VideoCallService : Service() {
    override fun onBind(i: Intent?) = null
    override fun onStartCommand(i: Intent?, f: Int, id: Int): Int {
        val open = PendingIntent.getActivity(this, 20, Intent(this, VideoCallActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val who = Video.call.value?.name ?: "a contact"
        val n = Notification.Builder(this, Video.CH_CALL).setSmallIcon(R.drawable.ic_link).setContentTitle("Call with $who")
            .setContentText("Tap to return to the call").setContentIntent(open).setOngoing(true).setCategory(Notification.CATEGORY_CALL).build()
        // Only the kinds that are allowed right now: Android stops the app for claiming more.
        var type = 0
        if (checkSelfPermission(android.Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) type = type or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
        if (checkSelfPermission(android.Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) type = type or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA
        try { startForeground(3, n, type) } catch (_: Exception) { stopSelf() }
        return START_NOT_STICKY
    }
}
