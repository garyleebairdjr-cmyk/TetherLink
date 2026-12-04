package link.tether.app

import androidx.compose.ui.semantics.Role
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import link.tether.protocol.CallDetails
import link.tether.protocol.Quality

/**
 * "Call details": off until opened, then the numbers of each connection, every 2 s (the same
 * lines as the computer's Call details). [names] turns a room into the person's name.
 */
@Composable
fun CallDetailsSheet(names: (String) -> String, close: () -> Unit) {
    AlertDialog(onDismissRequest = close,
        title = { Text("Call details") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                if (Video.details.isEmpty()) Text("Waiting for the first numbers…")
                Video.details.toSortedMap().forEach { (room, snap) ->
                    if (Video.details.size > 1) Text(if (room == "sfu") "The group-call server" else names(room), fontWeight = FontWeight.SemiBold,
                        modifier = Modifier.padding(top = 8.dp).semantics { heading() })
                    CallDetails.lines(snap).forEach { (k, v) ->
                        Row(Modifier.fillMaxWidth()) {
                            Text(k, Modifier.weight(0.42f), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            Text(v, Modifier.weight(0.58f), style = MaterialTheme.typography.bodySmall)
                        }
                    }
                }
                Text("Nothing here is logged or stored. The relay's address is shown only in part.", style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 8.dp))
            }
        },
        confirmButton = { TextButton(close) { Text("Close") } })
}

/** Video calls > Picture quality: the same choices as the computer's Settings > Video. */
@Composable
fun PictureQuality(close: () -> Unit) {
    var lines by remember { mutableIntStateOf(VideoQuality.lines) }
    var fps by remember { mutableIntStateOf(VideoQuality.fps) }
    var saver by remember { mutableStateOf(VideoQuality.dataSaver) }
    var fallback by remember { mutableStateOf(VideoQuality.audioFallback) }
    fun save() = VideoQuality.set(lines, fps, saver, fallback)
    @Composable fun Note(t: String) = Text(t, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    AlertDialog(onDismissRequest = close,
        title = { Text("Picture quality") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Largest camera picture")
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Quality.RESOLUTIONS.forEach { r -> FilterChip(lines == r, { lines = r; save() }, { Text("${r}p") }) }
                }
                Text("Most pictures per second")
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Quality.FRAME_RATES.forEach { r -> FilterChip(fps == r, { fps = r; save() }, { Text("$r") }) }
                }
                Note("On a slower connection the camera sends less by itself; these are the most it sends.")
                Row(Modifier.fillMaxWidth().toggleable(saver, role = Role.Switch) { saver = it; save() }.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) { Text("Data saver"); Note("A small camera picture (360p, 15 a second, at most 300 kbit/s) and a shared screen at 5 pictures a second.") }
                    Switch(saver, null)
                }
                Row(Modifier.fillMaxWidth().toggleable(fallback, role = Role.Switch) { fallback = it; save() }.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) { Text("Sound only when too slow"); Note("When the connection cannot carry pictures, your camera pauses and sound continues; it comes back when there is room.") }
                    Switch(fallback, null)
                }
                Note("Sound always goes first. A shared screen keeps its sharpness and sends fewer pictures a second instead.")
            }
        },
        confirmButton = { TextButton(close) { Text("Close") } })
}
