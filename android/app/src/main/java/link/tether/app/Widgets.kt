package link.tether.app

import android.content.Context
import android.graphics.Bitmap
import android.net.Uri
import android.provider.ContactsContract
import android.text.format.DateFormat
import android.text.format.DateUtils
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import link.tether.protocol.Ui
import java.util.concurrent.ConcurrentHashMap

/** A person's picture from the phone's contacts, or their initials on their own colour, as on the computer. */
@Composable
fun Avatar(name: String, number: String = "", group: Boolean = false, size: Dp = 44.dp) {
    val c = LocalContext.current
    val photo by produceState<Bitmap?>(Photos.cached(number), number) { if (number.isNotEmpty()) value = withContext(Dispatchers.IO) { Photos.get(c, number) } }
    val hue = Ui.hue(name.ifEmpty { number }).toFloat()
    val bg = Color.hsl(hue, .45f, .55f)
    Box(Modifier.size(size).clip(CircleShape).background(bg), Alignment.Center) {
        val p = photo
        when {
            p != null -> Image(p.asImageBitmap(), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
            group -> Icon(Ico["people"], null, Modifier.size(size * .55f), tint = Color.White)
            else -> {
                val i = Ui.initials(name)
                if (i.isEmpty()) Icon(Ico["person"], null, Modifier.size(size * .55f), tint = Color.White)
                else Text(i, color = Color.White, fontWeight = FontWeight.SemiBold, fontSize = (size.value * .38f / androidx.compose.ui.platform.LocalDensity.current.fontScale).sp)
            }
        }
    }
}

/** Contact thumbnails by number, read once each. */
object Photos {
    private val got = ConcurrentHashMap<String, Any>()
    private val NONE = Any()
    fun cached(number: String) = got[Ui.numberKey(number)] as? Bitmap
    fun get(c: Context, number: String): Bitmap? {
        val k = Ui.numberKey(number).ifEmpty { return null }
        got[k]?.let { return it as? Bitmap }
        if (Demo.on) return null
        val b = runCatching {
            val u = Uri.withAppendedPath(ContactsContract.PhoneLookup.CONTENT_FILTER_URI, Uri.encode(number))
            val thumb = c.contentResolver.query(u, arrayOf(ContactsContract.PhoneLookup.PHOTO_THUMBNAIL_URI), null, null, null)?.use { q ->
                if (q.moveToFirst()) q.getString(0) else null
            } ?: return@runCatching null
            c.contentResolver.openInputStream(Uri.parse(thumb))?.use { android.graphics.BitmapFactory.decodeStream(it) }
        }.getOrNull()
        got[k] = b ?: NONE
        return b
    }
    fun forget() = got.clear()
}

/** Today: the time; earlier: the date, as the desktop's when(). */
fun whenLabel(c: Context, ms: Long, now: Long = System.currentTimeMillis()): String =
    if (DateUtils.isToday(ms)) DateFormat.getTimeFormat(c).format(ms)
    else DateUtils.formatDateTime(c, ms, DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_MONTH or
        if (now - ms > 300L * 86_400_000) DateUtils.FORMAT_SHOW_YEAR else DateUtils.FORMAT_NO_YEAR)

/** "Today", "Yesterday", or the weekday and date, as the desktop's dayLabel(). */
fun dayLabel(c: Context, ms: Long, now: Long = System.currentTimeMillis()): String = when {
    DateUtils.isToday(ms) -> "Today"
    DateUtils.isToday(ms + 86_400_000) -> "Yesterday"
    else -> DateUtils.formatDateTime(c, ms, DateUtils.FORMAT_SHOW_WEEKDAY or DateUtils.FORMAT_SHOW_DATE or
        if (java.util.Calendar.getInstance().apply { timeInMillis = ms }.get(java.util.Calendar.YEAR) != java.util.Calendar.getInstance().apply { timeInMillis = now }.get(java.util.Calendar.YEAR))
            DateUtils.FORMAT_SHOW_YEAR else DateUtils.FORMAT_NO_YEAR)
}

/** A calendar day number in the phone's time zone, for grouping messages. */
fun dayOf(ms: Long): Long = java.time.Instant.ofEpochMilli(ms).atZone(java.time.ZoneId.systemDefault()).toLocalDate().toEpochDay()

/** A screen's title row: the title, optional actions, and Settings. */
@Composable
fun TabTop(title: String, settings: () -> Unit, actions: @Composable RowScope.() -> Unit = {}) =
    Row(Modifier.fillMaxWidth().padding(start = 20.dp, end = 8.dp, top = 8.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(title, style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f), maxLines = 1,
            softWrap = false, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
        actions()
        IconButton(settings) { Icon(Ico["gear"], "Settings") }
    }
