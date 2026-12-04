package link.tether.app

import androidx.compose.ui.semantics.Role
import androidx.compose.foundation.selection.toggleable
import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.media.projection.MediaProjectionManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.google.zxing.BarcodeFormat
import com.journeyapps.barcodescanner.BarcodeEncoder
import kotlinx.coroutines.delay
import kotlinx.serialization.json.*
import link.tether.protocol.str

/**
 * The phone's screen for a group call. A phone shows at most four tiles at once (two by two) so
 * names and faces stay readable; with a shared screen, the share takes the screen and the people
 * become a strip of small tiles. Tiles that are not on screen do not draw, and their people are
 * asked to stop sending their camera to this phone.
 */
@Composable
fun GroupCallScreen(c: VCall, renderer: @Composable (CallEngine.Sink, Boolean, Modifier, Boolean) -> Unit) {
    val ctx = LocalContext.current
    val conf by Video.conf
    var mic by remember { mutableStateOf(CallEngine.micOn) }
    var cam by remember { mutableStateOf(CallEngine.camOn && c.kind == "video") }
    var speaker by remember { mutableStateOf(CallEngine.speakerOn) }
    var sheet by remember { mutableStateOf(VideoDemo.sheet) }
    var pinned by remember { mutableStateOf("") }
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(Unit) { while (true) { delay(1000); now = System.currentTimeMillis() } }
    val me = conf?.str("me") ?: ""
    val legs = Video.legs.values.sortedBy { it.fp }
    // The newest share takes the screen unless someone is pinned.
    val sharing = legs.filter { it.share == "on" }
    val stage: GLeg? = legs.firstOrNull { it.room == pinned } ?: sharing.lastOrNull()
    val stageShare = stage != null && stage.share == "on" && pinned != stage.room + "#cam"
    val consent = rememberLauncherForActivityResult(StartActivityForResult()) { r -> Video.shareConsent(if (r.resultCode == Activity.RESULT_OK) r.data else null) }
    // Off-screen tiles: their camera is neither drawn nor sent to us.
    val portrait = LocalConfiguration.current.screenWidthDp < LocalConfiguration.current.screenHeightDp
    val maxTiles = if (stage != null) 3 else 3 // others besides me, readable on a phone
    val visible = (if (stage != null) legs.filter { it.room != stage.room || stageShare } else legs).take(maxTiles).map { it.room }.toSet() +
        listOfNotNull(stage?.room?.takeIf { !stageShare })
    LaunchedEffect(visible, legs.size) { for (l in legs) Video.viewCam(l.room, l.room in visible) }

    Box(Modifier.fillMaxSize().background(Color(0xFF10131D))) {
        Column(Modifier.fillMaxSize().safeDrawingPadding()) {
            // Top: lock, count, time, hands.
            Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                val viaServer = conf?.str("mode") == "sfu"
                Text(if (viaServer) "🔒 Encrypted · server" else "🔒 Encrypted", color = Color.White, fontSize = 13.sp, modifier = Modifier.background(Color(0x33FFFFFF), RoundedCornerShape(99.dp)).padding(horizontal = 8.dp, vertical = 2.dp)
                    .semantics { contentDescription = if (viaServer)
                        "Encrypted end to end. The call goes through the group-call server: every picture and sound is encrypted with the call's key before it leaves this phone, and the server forwards what it cannot read. It sees who is in the call, when, and how much each person sends."
                        else "Encrypted end to end. Each person's media goes directly to each other person." })
                val n = Video.members().size.coerceAtLeast(1)
                Text("Group · $n", color = Color.White, fontWeight = FontWeight.SemiBold)
                if ((conf?.get("locked") as? JsonPrimitive)?.booleanOrNull == true) Text("Locked", color = Color.White, fontSize = 12.sp, modifier = Modifier.background(Color(0x33FFFFFF), RoundedCornerShape(99.dp)).padding(horizontal = 8.dp, vertical = 2.dp))
                val secs = if (c.since > 0) (now - c.since) / 1000 else 0
                Text(if (c.phase == "connected") "%d:%02d".format(secs / 60, secs % 60) else c.words, color = Color.White.copy(alpha = .8f), fontSize = 13.sp)
            }
            if (c.share == "on") Row(Modifier.fillMaxWidth().background(Color(0xFFC62828)).padding(horizontal = 12.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("You are sharing your screen with everyone", color = Color.White, fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
                TextButton({ Video.stopShare() }) { Text("Stop", color = Color.White) }
            }
            val hands = Video.hands.filter { it.value }.keys.map { if (it == me) "You" else Video.nameOf(it) }
            if (hands.isNotEmpty()) Text("✋ " + hands.joinToString(", "), color = Color(0xFFFFD35C), modifier = Modifier.padding(horizontal = 12.dp))
            if (Video.isHost() && Video.waiting().isNotEmpty()) FilledTonalButton({ sheet = "people" }, Modifier.padding(horizontal = 12.dp)) { Text("${Video.waiting().size} waiting to join") }
            val n = Video.members().size
            if (n > ((conf?.get("warnAt") as? JsonPrimitive)?.intOrNull ?: 3) && conf?.str("mode") == "mesh")
                Text("With $n people your camera goes out ${n - 1} times (about ${(n - 1) * 12 / 10.0} Mbit/s up). Turn the camera off if the call stutters.",
                    color = Color.White, fontSize = 12.sp, modifier = Modifier.padding(horizontal = 12.dp).background(Color(0xFF6B4B00), RoundedCornerShape(6.dp)).padding(6.dp))

            // Tiles.
            Box(Modifier.weight(1f).fillMaxWidth().padding(6.dp)) {
                if (stage != null) {
                    Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Box(Modifier.weight(1f).fillMaxWidth()) {
                            Tile(stage, stageShare, true, pinned == stage.room || pinned == stage.room + "#cam", renderer, { pinned = if (pinned.isEmpty()) stage.room else "" })
                        }
                        Row(Modifier.height(if (portrait) 110.dp else 80.dp).fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            SelfTile(cam, renderer, Modifier.weight(1f))
                            legs.filter { it.room in visible && !(it.room == stage.room && !stageShare) }.take(3).forEach { l ->
                                Box(Modifier.weight(1f)) { Tile(l, false, false, false, renderer) { pinned = l.room + "#cam" } }
                            }
                        }
                    }
                } else {
                    val all = listOf<GLeg?>(null) + legs.take(maxTiles)
                    val cols = if (all.size <= 2 && portrait) 1 else 2
                    Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        all.chunked(cols).forEach { row ->
                            Row(Modifier.weight(1f).fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                row.forEach { l -> Box(Modifier.weight(1f).fillMaxHeight()) {
                                    if (l == null) SelfTile(cam, renderer, Modifier.fillMaxSize()) else Tile(l, false, false, false, renderer) { pinned = l.room + "#cam" }
                                } }
                                if (row.size < cols) Spacer(Modifier.weight(1f))
                            }
                        }
                    }
                }
                if (pinned.isNotEmpty()) TextButton({ pinned = "" }, Modifier.align(Alignment.TopEnd)) { Text("Unpin", color = Color.White) }
            }

            // Controls: wrap on narrow screens, so Leave is always there.
            FlowRow(Modifier.fillMaxWidth().background(Color(0x66000000)).padding(8.dp), horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                GCtl(if (mic) "Mute" else "Unmute", !mic) { mic = !mic; CallEngine.mute(!mic); Video.sendState(cam, mic) }
                if (c.kind == "video") GCtl(if (cam) "Camera off" else "Camera on", !cam) { cam = !cam; CallEngine.camera(cam); Video.sendState(cam, mic) }
                GCtl(if (speaker) "Speaker" else "Earpiece", false) { speaker = !speaker; CallEngine.speaker(speaker) }
                GCtl(when (c.share) { "on" -> "Stop sharing"; "asking" -> "Choosing…"; else -> "Share" }, c.share == "on", c.phase == "connected" && c.share != "asking") {
                    if (c.share == "on") Video.stopShare() else { Video.askShare(); consent.launch(ctx.getSystemService(MediaProjectionManager::class.java).createScreenCaptureIntent()) }
                }
                val up = Video.hands[me] == true
                GCtl(if (up) "Lower hand" else "Raise hand", up) { Video.raiseHand(!up) }
                GCtl("People" + if (Video.isHost() && Video.waiting().isNotEmpty()) " (${Video.waiting().size})" else "", sheet == "people") { sheet = "people" }
                GCtl("Chat" + if (Video.unread.value > 0) " (${Video.unread.value})" else "", sheet == "chat") { sheet = "chat"; Video.unread.value = 0 }
                GCtl("Details", sheet == "details") { sheet = "details" }
                Button({ Video.hangUp() }, Modifier.sizeIn(minWidth = 72.dp, minHeight = 52.dp), colors = ButtonDefaults.buttonColors(containerColor = Color(0xFFD33F3F), contentColor = Color.White)) { Text("Leave") }
            }
        }
    }
    if (sheet == "people") People { sheet = "" }
    if (sheet == "chat") Chat { sheet = ""; Video.unread.value = 0 }
    if (sheet == "details") CallDetailsSheet({ room -> Video.legs[room]?.fp?.let { Video.nameOf(it) } ?: "Someone" }) { sheet = "" }
}

@Composable
private fun GCtl(label: String, on: Boolean, enabled: Boolean = true, go: () -> Unit) =
    FilledTonalButton(go, Modifier.sizeIn(minWidth = 52.dp, minHeight = 52.dp), enabled = enabled,
        colors = if (on) ButtonDefaults.filledTonalButtonColors(containerColor = Color.White, contentColor = Color(0xFF10131D)) else ButtonDefaults.filledTonalButtonColors()) {
        Text(label, fontSize = 12.sp)
    }

@Composable
private fun SelfTile(cam: Boolean, renderer: @Composable (CallEngine.Sink, Boolean, Modifier, Boolean) -> Unit, m: Modifier) {
    Box(m.fillMaxSize().clip(RoundedCornerShape(10.dp)).background(Color(0xFF1D2130)), contentAlignment = Alignment.Center) {
        if (cam) renderer(CallEngine.localSink, CallEngine.isFront(), Modifier.fillMaxSize().semantics { contentDescription = "Your camera" }, true)
        else Text("You", color = Color.White)
        Label(if (CallEngine.micOn) "You" else "You · muted", Modifier.align(Alignment.BottomStart))
    }
}

@Composable
private fun Tile(l: GLeg, share: Boolean, big: Boolean, pinned: Boolean, renderer: @Composable (CallEngine.Sink, Boolean, Modifier, Boolean) -> Unit, pin: () -> Unit) {
    val name = Video.nameOf(l.fp)
    val m = Video.members().firstOrNull { it.str("fp") == l.fp }
    val guest = (m?.get("guest") as? JsonPrimitive)?.booleanOrNull == true
    val host = (m?.get("host") as? JsonPrimitive)?.booleanOrNull == true
    val leg = CallEngine.leg(l.room)
    val label = (if (Video.hands[l.fp] == true) "✋ " else "") + (if (share) "$name’s screen" else name) +
        (if (!share && guest) " · guest" else "") + (if (!share && host) " · host" else "") + (if (!share && !l.mic) " · muted" else "")
    Box(Modifier.fillMaxSize().clip(RoundedCornerShape(10.dp)).background(if (share) Color.Black else Color(0xFF1D2130))
        .then(if (pinned) Modifier.border(2.dp, Color(0xFF8FA0FF), RoundedCornerShape(10.dp)) else Modifier), contentAlignment = Alignment.Center) {
        when {
            leg == null || !l.connected -> Text("$name\nConnecting…", color = Color.White)
            share -> renderer(leg.screen, false, Modifier.fillMaxSize().semantics { contentDescription = "$name’s screen" }, !big)
            l.cam -> renderer(leg.cam, false, Modifier.fillMaxSize().semantics { contentDescription = "$name’s camera" }, !big)
            l.slow -> Text("$name\nPictures paused: the connection is too slow. Sound continues.", color = Color.White, fontSize = if (big) 18.sp else 12.sp,
                modifier = Modifier.padding(8.dp))
            else -> Text(name, color = Color.White, fontSize = if (big) 24.sp else 14.sp)
        }
        Label(label, Modifier.align(Alignment.BottomStart))
        TextButton(pin, Modifier.align(Alignment.TopEnd).semantics { contentDescription = if (pinned) "Unpin $name" else "Pin $name: keep large" }) {
            Text(if (pinned) "Unpin" else "Pin", color = Color.White, fontSize = 11.sp)
        }
    }
}

@Composable
private fun Label(t: String, m: Modifier) =
    Text(t, color = Color.White, fontSize = 12.sp, maxLines = 1, modifier = m.padding(4.dp).background(Color(0xBB000000), RoundedCornerShape(4.dp)).padding(horizontal = 6.dp, vertical = 2.dp))

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun People(close: () -> Unit) {
    val ctx = LocalContext.current
    val conf by Video.conf
    var link by remember { mutableStateOf(VideoDemo.invite) }
    var minutes by remember { mutableIntStateOf(60) }
    var confirmEnd by remember { mutableStateOf(false) }
    var removing by remember { mutableStateOf<JsonObject?>(null) }
    val host = Video.isHost()
    ModalBottomSheet(close) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 20.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("In the call", style = MaterialTheme.typography.titleMedium)
            Video.members().forEach { m ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    val tags = listOfNotNull("guest".takeIf { (m["guest"] as? JsonPrimitive)?.booleanOrNull == true }, "host".takeIf { (m["host"] as? JsonPrimitive)?.booleanOrNull == true })
                    Text((if ((m["me"] as? JsonPrimitive)?.booleanOrNull == true) "You" else m.str("name")) + tags.joinToString("") { " · $it" }, Modifier.weight(1f))
                    if (host && (m["me"] as? JsonPrimitive)?.booleanOrNull != true) OutlinedButton({ removing = m }) { Text("Remove") }
                }
            }
            if (host) {
                if (Video.waiting().isNotEmpty()) {
                    Text("Waiting to join", style = MaterialTheme.typography.titleMedium)
                    Video.waiting().forEach { w ->
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            Text(w.str("name") + " · guest", Modifier.weight(1f))
                            Button({ Video.admit(w.str("fp"), true) }) { Text("Let in") }
                            OutlinedButton({ Video.admit(w.str("fp"), false) }) { Text("Refuse") }
                        }
                    }
                }
                Text("Invite", style = MaterialTheme.typography.titleMedium)
                val inCall = Video.members().map { it.str("fp") }.toSet()
                Video.contacts.filter { it.str("fp") !in inCall }.forEach { k ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(k.str("name"), Modifier.weight(1f))
                        FilledTonalButton({ Video.invite(k.str("fp")) }) { Text("Call in") }
                    }
                }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("Link valid for", Modifier.weight(1f))
                    listOf(15 to "15 min", 60 to "1 h", 1440 to "1 day").forEach { (m, t) -> FilterChip(minutes == m, { minutes = m }, { Text(t) }) }
                }
                OutlinedButton({ Video.inviteLink(minutes) { link = it } }) { Text("New invite link") }
                link?.let { l ->
                    val qr = remember(l) { runCatching { BarcodeEncoder().encodeBitmap(l, BarcodeFormat.QR_CODE, 640, 640) }.getOrNull() }
                    qr?.let { Image(it.asImageBitmap(), "QR code of the invite link", Modifier.size(220.dp).align(Alignment.CenterHorizontally)) }
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Button({ ctx.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Tether Link invite", l)); Video.say("Link copied.") }) { Text("Copy link") }
                        OutlinedButton({ ctx.startActivity(android.content.Intent.createChooser(android.content.Intent(android.content.Intent.ACTION_SEND).setType("text/plain").putExtra(android.content.Intent.EXTRA_TEXT, l), "Send the invite")) }) { Text("Send…") }
                    }
                    Text("Anyone with this link can ask to join until it expires. It holds the room key: send it only to the people you invite.", style = MaterialTheme.typography.bodySmall)
                }
                val inv = (conf?.get("invites") as? JsonArray)?.size ?: 0
                if (inv > 0) TextButton({ Video.revokeLinks(); link = null }) { Text("Revoke all $inv link${if (inv == 1) "" else "s"}") }
                Text("Room", style = MaterialTheme.typography.titleMedium)
                Row(Modifier.fillMaxWidth().toggleable((conf?.get("waitingRoom") as? JsonPrimitive)?.booleanOrNull != false, role = Role.Switch) { Video.waitingRoom(it) }.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("People with a link wait until I let them in", Modifier.weight(1f))
                    Switch((conf?.get("waitingRoom") as? JsonPrimitive)?.booleanOrNull != false, null)
                }
                Row(Modifier.fillMaxWidth().toggleable((conf?.get("locked") as? JsonPrimitive)?.booleanOrNull == true, role = Role.Switch) { Video.lockRoom(it) }.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("Lock the room: nobody new can join", Modifier.weight(1f))
                    Switch((conf?.get("locked") as? JsonPrimitive)?.booleanOrNull == true, null)
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton({ Video.muteAll() }) { Text("Mute everyone") }
                    Button({ confirmEnd = true }, colors = ButtonDefaults.buttonColors(containerColor = Color(0xFFD33F3F), contentColor = Color.White)) { Text("End for everyone") }
                }
            }
            Spacer(Modifier.height(24.dp))
        }
    }
    if (confirmEnd) AlertDialog({ confirmEnd = false }, title = { Text("End the call for everyone?") },
        confirmButton = { TextButton({ confirmEnd = false; close(); Video.endForAll() }) { Text("End for everyone") } },
        dismissButton = { TextButton({ confirmEnd = false }) { Text("Cancel") } })
    removing?.let { m -> AlertDialog({ removing = null }, title = { Text("Remove ${m.str("name")}?") }, text = { Text("They cannot come back with the same link.") },
        confirmButton = { TextButton({ Video.removeMember(m.str("fp")); removing = null }) { Text("Remove") } },
        dismissButton = { TextButton({ removing = null }) { Text("Cancel") } }) }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Chat(close: () -> Unit) {
    var draft by remember { mutableStateOf("") }
    val list = rememberLazyListState()
    LaunchedEffect(Video.chat.size) { if (Video.chat.isNotEmpty()) list.animateScrollToItem(Video.chat.size - 1) }
    ModalBottomSheet(close) {
        Column(Modifier.padding(horizontal = 16.dp).fillMaxHeight(0.8f)) {
            Text("Chat", style = MaterialTheme.typography.titleMedium)
            Text("Encrypted to the people in the call. Not kept after the call.", style = MaterialTheme.typography.bodySmall)
            LazyColumn(Modifier.weight(1f).fillMaxWidth(), state = list) {
                items(Video.chat) { m ->
                    Column(Modifier.padding(vertical = 4.dp)) {
                        Text(m.name, fontWeight = FontWeight.SemiBold, color = if (m.mine) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface)
                        Text(m.text)
                    }
                }
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                OutlinedTextField(draft, { draft = it.take(2000) }, Modifier.weight(1f), placeholder = { Text("Message everyone") })
                Button({ Video.sendChat(draft); draft = "" }, Modifier.padding(start = 6.dp)) { Text("Send") }
            }
            Spacer(Modifier.height(16.dp))
        }
    }
}
