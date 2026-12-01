package link.tether.app

import android.app.Activity
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.telephony.SmsManager
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import link.tether.protocol.MmsPdu
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

/** Sends SMS and group MMS, waiting for the radio's answer. */
class Sender(private val c: Context) {
    private val handler by lazy { Handler(HandlerThread("sms").apply { start() }.looper) }

    private fun manager(): SmsManager =
        if (Build.VERSION.SDK_INT >= 31) c.getSystemService(SmsManager::class.java)
        else @Suppress("DEPRECATION") SmsManager.getDefault()

    fun send(to: List<String>, text: String): Pair<String, String> {
        if (to.isEmpty() || !to.all(Messages::isPhone)) return "failed" to "This chat can only be answered through Google Messages"
        return if (to.size == 1) sms(to[0], text) else mms(to, text)
    }

    private fun sms(to: String, text: String): Pair<String, String> {
        val m = manager()
        val parts = m.divideMessage(text)
        return await(parts.size) { pi -> m.sendMultipartTextMessage(to, null, parts, ArrayList(List(parts.size) { pi() }), null) }
    }

    private fun mms(to: List<String>, text: String): Pair<String, String> {
        val dir = File(c.cacheDir, "mms").apply { mkdirs() }
        val f = File.createTempFile("out", ".pdu", dir)
        try {
            f.writeBytes(MmsPdu.textMessage(to, text, "T" + System.currentTimeMillis().toString(16)))
            val uri = FileProvider.getUriForFile(c, "link.tether.app.files", f)
            for (p in listOf("com.android.phone", "com.android.mms.service"))
                c.grantUriPermission(p, uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            return await(1) { pi -> manager().sendMultimediaMessage(c, uri, null, null, pi()) }
        } finally {
            f.delete()
        }
    }

    private fun await(n: Int, start: (() -> PendingIntent) -> Unit): Pair<String, String> {
        val action = "link.tether.app.SENT." + System.nanoTime()
        val left = CountDownLatch(n)
        val bad = AtomicInteger(0)
        val r = object : BroadcastReceiver() {
            override fun onReceive(x: Context, i: Intent) {
                if (resultCode != Activity.RESULT_OK) bad.set(if (resultCode == 0) 1 else resultCode)
                left.countDown()
            }
        }
        ContextCompat.registerReceiver(c, r, IntentFilter(action), null, handler, ContextCompat.RECEIVER_NOT_EXPORTED)
        val ids = AtomicInteger(0)
        try {
            try {
                start {
                    PendingIntent.getBroadcast(c, ids.incrementAndGet(), Intent(action).setPackage(c.packageName),
                        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_ONE_SHOT)
                }
            } catch (e: SecurityException) {
                return "failed" to "Tether Link is not allowed to send SMS"
            } catch (e: IllegalArgumentException) {
                return "failed" to (e.message ?: "invalid message")
            }
            if (!left.await(60, TimeUnit.SECONDS)) return "unknown" to "No answer from the mobile network yet. Check your phone before sending again."
            return if (bad.get() == 0) "sent" to "" else "failed" to "The phone could not send it (code ${bad.get()})"
        } finally {
            c.unregisterReceiver(r)
        }
    }
}
