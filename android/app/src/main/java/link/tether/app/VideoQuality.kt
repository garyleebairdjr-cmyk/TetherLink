package link.tether.app

import android.content.Context
import android.content.SharedPreferences
import link.tether.protocol.Quality

/**
 * Picture quality settings (Video calls > Picture quality): the largest camera picture, the most
 * pictures per second, data saver, and whether pictures pause when the connection is too slow.
 * The same choices as the computer's Settings > Video; the rules are link.tether.protocol.Quality.
 */
object VideoQuality {
    private var sp: SharedPreferences? = null
    @Volatile var lines = 720; private set
    @Volatile var fps = 30; private set
    @Volatile var dataSaver = false; private set
    @Volatile var audioFallback = true; private set

    fun load(c: Context) {
        val p = c.applicationContext.getSharedPreferences("video-quality", Context.MODE_PRIVATE)
        sp = p
        lines = p.getInt("lines", 720).takeIf { it in Quality.RESOLUTIONS } ?: 720
        fps = p.getInt("fps", 30).takeIf { it in Quality.FRAME_RATES } ?: 30
        dataSaver = p.getBoolean("dataSaver", false)
        audioFallback = p.getBoolean("audioFallback", true)
    }

    fun set(lines: Int = this.lines, fps: Int = this.fps, dataSaver: Boolean = this.dataSaver, audioFallback: Boolean = this.audioFallback) {
        if (lines in Quality.RESOLUTIONS) this.lines = lines
        if (fps in Quality.FRAME_RATES) this.fps = fps
        this.dataSaver = dataSaver
        this.audioFallback = audioFallback
        sp?.edit()?.putInt("lines", this.lines)?.putInt("fps", this.fps)?.putBoolean("dataSaver", dataSaver)?.putBoolean("audioFallback", audioFallback)?.apply()
        // A call in progress takes the new limits at once.
        CallEngine.applyQuality()
    }

    fun limits() = Quality.limits(lines, fps, dataSaver)
}
