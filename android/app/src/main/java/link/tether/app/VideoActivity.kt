package link.tether.app

import androidx.compose.ui.semantics.Role
import androidx.compose.foundation.selection.toggleable
import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.google.zxing.BarcodeFormat
import com.journeyapps.barcodescanner.BarcodeEncoder
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import kotlinx.serialization.json.JsonObject
import link.tether.protocol.*
import kotlin.concurrent.thread

/** Video calls: contacts who use Tether Link, adding one, and calling. */
class VideoActivity : ComponentActivity() {
    override fun onCreate(b: Bundle?) {
        super.onCreate(b)
        enableEdgeToEdge()
        if (!VideoDemo.start(this)) Video.start(this)
        setContent {
            MaterialTheme(if (isSystemInDarkTheme()) darkColorScheme() else lightColorScheme()) {
                Surface(Modifier.fillMaxSize()) { VideoHome(this) }
            }
        }
    }
    override fun onDestroy() { super.onDestroy(); if (isFinishing) Video.closePairing() }
}

/** The permissions a call needs, asked for only when calling or answering. */
fun callPermissions(kind: String) = if (kind == "audio") arrayOf(Manifest.permission.RECORD_AUDIO)
    else arrayOf(Manifest.permission.RECORD_AUDIO, Manifest.permission.CAMERA)

/** The video-calls screen: its own activity, and the Video tab of the main screen. */
@Composable
fun VideoHome(a: ComponentActivity, top: (@Composable () -> Unit)? = null) {
    var adding by remember { mutableStateOf(false) }
    var internet by remember { mutableStateOf(false) }
    var quality by remember { mutableStateOf(VideoDemo.quality) }
    var open by remember { mutableStateOf<String?>(null) }
    var pending by remember { mutableStateOf<Pair<JsonObject, String>?>(null) }
    val msg by Video.message
    val snack = remember { SnackbarHostState() }
    val inCall by Video.call
    // During a call the call screen shows the notes; this screen takes them once it is over.
    LaunchedEffect(msg, inCall) { if (msg.isNotEmpty() && inCall == null) { snack.showSnackbar(msg); Video.message.value = "" } }
    fun place(c: JsonObject, kind: String) {
        Video.startCall(c.str("fp"), c.str("name"), kind) { err -> a.runOnUiThread { if (err != null) Video.say(err) } }
        a.startActivity(Intent(a, VideoCallActivity::class.java))
    }
    val perms = rememberLauncherForActivityResult(RequestMultiplePermissions()) { r ->
        val (c, kind) = pending ?: return@rememberLauncherForActivityResult
        pending = null
        if (r[Manifest.permission.RECORD_AUDIO] == true) place(c, kind) else Video.say("A call needs the microphone. You can allow it in App info.")
    }
    fun call(c: JsonObject, kind: String) {
        if (callPermissions(kind).all { a.checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED }) place(c, kind)
        else { pending = c to kind; perms.launch(callPermissions(kind)) }
    }
    Scaffold(snackbarHost = { SnackbarHost(snack) }) { pad ->
        Column(Modifier.padding(pad).verticalScroll(rememberScrollState()).padding(horizontal = 20.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (top != null) Box(Modifier.weight(1f)) { top() }
                else Text("Video calls", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
                Button({ adding = true }) { Text("Add contact") }
            }
            if (Video.listenError.isNotEmpty()) Text(Video.listenError, color = MaterialTheme.colorScheme.error)
            GroupStart(a)
            if (Video.contacts.isEmpty()) Text("No video contacts yet. Add someone who uses Tether Link on their computer or Android phone: you pair once, then you can call each other directly on the same network.")
            Video.contacts.forEach { c ->
                Card(Modifier.fillMaxWidth()) {
                    Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Column(Modifier.weight(1f).clickable { open = c.str("fp") }.semantics { contentDescription = "${c.str("name")}, details" }) {
                            Text(c.str("name") + if (c.str("verified") == "true") "  ✓" else "", style = MaterialTheme.typography.titleMedium)
                            Text((if (c.str("linked") == "true") "Online now · " else "") + c.str("short"), style = MaterialTheme.typography.bodySmall)
                        }
                        FilledTonalButton({ call(c, "video") }, enabled = Video.call.value == null, modifier = Modifier.heightIn(min = 48.dp)) { Text("Video") }
                        OutlinedButton({ call(c, "audio") }, enabled = Video.call.value == null, modifier = Modifier.heightIn(min = 48.dp)) { Text("Audio") }
                    }
                }
            }
            Text("Calls go directly between devices and are encrypted end to end. On the same network they need nothing more; across the internet, add your own servers under Video calls and the internet.",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            OutlinedButton({ internet = true }, modifier = Modifier.heightIn(min = 48.dp)) { Text("Video calls and the internet") }
            OutlinedButton({ quality = true }, modifier = Modifier.heightIn(min = 48.dp)) { Text("Picture quality") }
        }
    }
    if (adding) AddContact(a) { adding = false }
    if (internet) Internet(a) { internet = false }
    if (quality) PictureQuality { quality = false }
    open?.let { fp -> Video.contacts.firstOrNull { it.str("fp") == fp }?.let { Details(it) { open = null } } }
    Video.pairCode.value?.let { (n, code) ->
        AlertDialog(
            onDismissRequest = { Video.peers?.answerCode(false); Video.pairCode.value = null },
            title = { Text("Does $n show this code?") },
            text = { Text(code.chunked(3).joinToString(" "), style = MaterialTheme.typography.displaySmall) },
            confirmButton = { TextButton({ Video.peers?.answerCode(true); Video.pairCode.value = null }) { Text("They match") } },
            dismissButton = { TextButton({ Video.peers?.answerCode(false); Video.pairCode.value = null }) { Text("Cancel") } },
        )
    }
}

@Composable
private fun AddContact(a: ComponentActivity, close: () -> Unit) {
    var tab by remember { mutableIntStateOf(0) }
    var busy by remember { mutableStateOf("") }
    var error by remember { mutableStateOf("") }
    var addr by remember { mutableStateOf("") }
    val nearby = remember { mutableStateListOf<Pair<String, String>>() }
    val link = remember { Video.openPairing() }
    val qr = remember(link) { runCatching { BarcodeEncoder().encodeBitmap(link, BarcodeFormat.QR_CODE, 640, 640) }.getOrNull() }
    DisposableEffect(Unit) { onDispose { Video.closePairing() } }
    fun pair(what: String, f: () -> String) {
        busy = what; error = ""
        thread {
            val r = runCatching(f)
            a.runOnUiThread { busy = ""; r.onSuccess { Video.say("$it is now a contact."); close() }.onFailure { error = it.message ?: "Could not add the contact." } }
        }
    }
    val scan = rememberLauncherForActivityResult(ScanContract()) { r -> r.contents?.let { t -> pair("Adding…") { Video.peers!!.pairQr(t) } } }
    LaunchedEffect(tab) { if (tab == 2) { nearby.clear(); Video.nearby(4000) { ad, n -> a.runOnUiThread { if (nearby.none { it.first == ad }) nearby.add(ad to n) } } } }
    AlertDialog(
        onDismissRequest = close,
        title = { Text("Add a video contact") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                ScrollableTabRow(tab, edgePadding = 0.dp) {
                    listOf("Scan", "My code", "Nearby", "Address").forEachIndexed { i, t -> Tab(tab == i, { tab = i }) { Text(t, Modifier.padding(10.dp)) } }
                }
                when (tab) {
                    0 -> {
                        Text("On the other device, open Tether Link's Add contact and show its code, then scan it.")
                        Button({ scan.launch(ScanOptions().setDesiredBarcodeFormats(ScanOptions.QR_CODE).setBeepEnabled(false).setOrientationLocked(false).setPrompt("Scan the other device's contact code")) },
                            enabled = busy.isEmpty()) { Text("Scan code") }
                    }
                    1 -> {
                        Text("Let the other device scan this. Anyone who scans it while it shows can add you.")
                        qr?.let { Image(it.asImageBitmap(), "Contact code for scanning", Modifier.size(240.dp).align(Alignment.CenterHorizontally)) }
                        Video.peers?.addrs?.firstOrNull()?.let { Text("Or enter this address on the other device: $it", style = MaterialTheme.typography.bodySmall) }
                    }
                    2 -> {
                        Text("Devices on this network with Add contact open.")
                        if (nearby.isEmpty()) Text("Looking…", style = MaterialTheme.typography.bodySmall)
                        nearby.forEach { (ad, n) -> OutlinedButton({ pair("Waiting for the code…") { Video.peers!!.pairCodeWith(ad) } }, enabled = busy.isEmpty(), modifier = Modifier.fillMaxWidth()) { Text(n) } }
                    }
                    3 -> {
                        OutlinedTextField(addr, { addr = it }, label = { Text("Address on the other device's screen") }, singleLine = true)
                        Button({ val t = addr.trim(); pair("Waiting for the code…") { Video.peers!!.pairCodeWith(if (':' in t) t else "$t:$DEFAULT_PEER_PORT") } }, enabled = busy.isEmpty() && addr.isNotBlank()) { Text("Pair with a 6-digit code") }
                    }
                }
                if (busy.isNotEmpty()) { Text(busy); LinearProgressIndicator(Modifier.fillMaxWidth()) }
                if (error.isNotEmpty()) Text(error, color = MaterialTheme.colorScheme.error)
            }
        },
        confirmButton = { TextButton(close) { Text("Close") } },
    )
}

@Composable
private fun Details(c: JsonObject, close: () -> Unit) {
    var name by remember { mutableStateOf(c.str("name")) }
    var askRemove by remember { mutableStateOf(false) }
    val fp = Crypto.unb64x32(c.str("fp"))
    AlertDialog(
        onDismissRequest = close,
        title = { Text(c.str("name")) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                OutlinedTextField(name, { name = it.take(60) }, label = { Text("Name") }, singleLine = true)
                Text("Safety number", style = MaterialTheme.typography.titleSmall)
                Text("Compare it with the one on ${c.str("name")}'s screen. If they match, nobody is in between.", style = MaterialTheme.typography.bodySmall)
                Text(c.str("safety").chunked(5).chunked(4).joinToString("\n") { it.joinToString("  ") }, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.titleMedium)
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Checkbox(c.str("verified") == "true", { yes -> thread { Video.peers?.setVerified(fp, yes) } })
                    Text("The numbers match")
                }
                TextButton({ askRemove = true }) { Text("Remove contact", color = MaterialTheme.colorScheme.error) }
            }
        },
        confirmButton = { TextButton({ if (name.isNotBlank() && name != c.str("name")) thread { Video.peers?.rename(fp, name) }; close() }) { Text("Done") } },
    )
    if (askRemove) AlertDialog(
        onDismissRequest = { askRemove = false },
        title = { Text("Remove ${c.str("name")}?") },
        text = { Text("You can no longer call each other until you pair again.") },
        confirmButton = { TextButton({ askRemove = false; thread { Video.peers?.remove(fp) }; close() }) { Text("Remove") } },
        dismissButton = { TextButton({ askRemove = false }) { Text("Cancel") } },
    )
}

/** Settings for calls across the internet. Everything starts empty; each server's role is said plainly. */
@Composable
private fun Internet(a: ComponentActivity, close: () -> Unit) {
    val now = NetVideo.cfg
    var lan by remember { mutableStateOf(now.lanOnly) }
    var stun by remember { mutableStateOf(now.stun.joinToString("\n")) }
    var turn by remember { mutableStateOf(now.turn) }
    var user by remember { mutableStateOf(NetVideo.loginUser()) }
    var pass by remember { mutableStateOf("") }
    var relay by remember { mutableStateOf(now.relayOnly) }
    var signal by remember { mutableStateOf(now.signal) }
    var said by remember { mutableStateOf(mapOf<String, Pair<Boolean, String>>()) }
    var busy by remember { mutableStateOf("") }
    var askPublic by remember { mutableStateOf(false) }
    val sig = remember { mutableStateOf(Video.peers?.signalState()) }
    LaunchedEffect(Unit) { while (true) { sig.value = Video.peers?.signalState(); kotlinx.coroutines.delay(1500) } }
    fun cfg() = NetCfg(stun.split('\n', ',', ' ').map { it.trim() }.filter { it.isNotEmpty() }.distinct().take(8), turn.trim(), signal.trim(), lan, relay)
    fun save(what: String): Boolean {
        if (what == "turn") NetVideo.saveLogin(user.trim(), pass.ifEmpty { null }).also { pass = "" }
        val err = NetVideo.save(cfg())
        said = said + (what to (if (err == null) true to "Saved." else false to err))
        return err == null
    }
    fun test(what: String) {
        if (!save(what)) return
        busy = what
        thread { val r = NetVideo.test(a, what); a.runOnUiThread { said = said + (what to r); busy = "" } }
    }
    @Composable fun Said(k: String) = said[k]?.let { (ok, t) -> Text(t, style = MaterialTheme.typography.bodySmall, color = if (ok) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error) }
    @Composable fun Note(t: String) = Text(t, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    AlertDialog(onDismissRequest = close,
        title = { Text("Video calls and the internet") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Note("On the same network, calls need nothing here. To call across the internet, add a STUN server, and for strict networks a TURN relay; a signaling server lets two devices find each other when neither can reach the other directly. You can run all three yourself. None is set unless you set it.")
                Row(Modifier.fillMaxWidth().toggleable(lan, role = Role.Switch) { lan = it; if (it) relay = false; save("lan") }.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) { Text("Local network only"); Note("No server is used, and contacts are only called at local addresses.") }
                    Switch(lan, null)
                }
                Said("lan")
                if (!lan) {
                    Text("STUN servers", style = MaterialTheme.typography.titleSmall)
                    Note("A STUN server learns this phone's public IP address and when calls start; it never sees or hears a call.")
                    OutlinedTextField(stun, { stun = it }, label = { Text("One per line, host or host:port") }, minLines = 2)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        TextButton({ save("stun") }) { Text("Save") }
                        TextButton({ test("stun") }, enabled = busy.isEmpty() && stun.isNotBlank()) { Text(if (busy == "stun") "Testing…" else "Test") }
                    }
                    TextButton({ askPublic = true }) { Text("Use public STUN servers…") }
                    Said("stun")
                    Text("TURN relay", style = MaterialTheme.typography.titleSmall)
                    Note("Carries the call when no direct path works. The relay sees both IP addresses, when and how much you talk, but cannot decrypt the call. UDP only. The login is kept only on this phone, never in backups.")
                    OutlinedTextField(turn, { turn = it }, label = { Text("Server") }, placeholder = { Text("turn.example.com:3478") }, singleLine = true)
                    OutlinedTextField(user, { user = it }, label = { Text("User name") }, singleLine = true)
                    OutlinedTextField(pass, { pass = it }, label = { Text("Password") }, placeholder = { Text(if (NetVideo.hasPassword()) "saved; type to change" else "") },
                        singleLine = true, visualTransformation = androidx.compose.ui.text.input.PasswordVisualTransformation())
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        TextButton({ save("turn") }) { Text("Save") }
                        TextButton({ test("turn") }, enabled = busy.isEmpty() && turn.isNotBlank()) { Text(if (busy == "turn") "Testing…" else "Test") }
                    }
                    Said("turn")
                    if (turn.isNotBlank()) Row(Modifier.fillMaxWidth().toggleable(relay, role = Role.Switch) { relay = it; save("turn") }.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) { Text("Calls only through the relay"); Note("The other side then never learns this phone's address. Calls may be slower.") }
                        Switch(relay, null)
                    }
                    Text("Signaling server", style = MaterialTheme.typography.titleSmall)
                    Note("Paste the address your server printed when it started: HOST:PORT/FINGERPRINT. It passes call setup between your devices; it cannot read or change it, and it learns which devices are online, which calls which, and when.")
                    OutlinedTextField(signal, { signal = it }, label = { Text("Address") }, placeholder = { Text("signal.example.com:47300/…") }, singleLine = true)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        TextButton({ save("signal") }) { Text("Save") }
                        TextButton({ test("signal") }, enabled = busy.isEmpty() && signal.isNotBlank()) { Text(if (busy == "signal") "Testing…" else "Test") }
                    }
                    Said("signal")
                    sig.value?.let { st -> if (NetVideo.cfg.signal.isNotEmpty()) when (st.str("state")) {
                        "connected" -> Note("Connected to the signaling server.")
                        "connecting" -> Note("Connecting to the signaling server…")
                        "error" -> Note(st.str("words"))
                    } }
                    Note("Android picks the UDP ports for calls itself; a port range cannot be set on the phone.")
                }
            }
        },
        confirmButton = { TextButton(close) { Text("Close") } })
    if (askPublic) AlertDialog(onDismissRequest = { askPublic = false },
        title = { Text("Use public STUN servers?") },
        text = { Text(NetVideo.PUBLIC_STUN.joinToString(", ") { "${it.first} (run by ${it.second})" } +
            ". A STUN server learns this phone's public IP address and the time each call starts, and its operator may keep that. It never sees or hears the call.") },
        confirmButton = { TextButton({ askPublic = false; stun = NetVideo.PUBLIC_STUN.joinToString("\n") { it.first }; save("stun") }) { Text("Use them") } },
        dismissButton = { TextButton({ askPublic = false }) { Text("Cancel") } })
}

/** Start a group call, or join one with an invite link (pasted, or read from its QR code). */
@Composable
private fun GroupStart(a: ComponentActivity) {
    var link by remember { mutableStateOf("") }
    var name by remember { mutableStateOf(a.getSharedPreferences("video", 0).getString("joinName", "") ?: "") }
    val joining by Video.joining
    fun open() = a.startActivity(Intent(a, VideoCallActivity::class.java))
    fun join(l: String) {
        a.getSharedPreferences("video", 0).edit().putString("joinName", name.trim()).apply()
        Video.joinWithLink(l, name.trim())
    }
    val perms = rememberLauncherForActivityResult(RequestMultiplePermissions()) { r ->
        if (r[Manifest.permission.RECORD_AUDIO] == true) { Video.startGroup(); open() } else Video.say("A call needs the microphone. You can allow it in App info.")
    }
    val scan = rememberLauncherForActivityResult(ScanContract()) { r -> r.contents?.let { link = it; join(it) } }
    LaunchedEffect(joining) { if (joining?.first == "admitted") open() }
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("Group calls", style = MaterialTheme.typography.titleMedium)
            Button({
                if (callPermissions("video").all { a.checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED }) { Video.startGroup(); open() } else perms.launch(callPermissions("video"))
            }, enabled = Video.call.value == null, modifier = Modifier.heightIn(min = 48.dp)) { Text("Start a group call") }
            OutlinedTextField(link, { link = it }, Modifier.fillMaxWidth(), label = { Text("Invite link") }, singleLine = true)
            OutlinedTextField(name, { name = it.take(60) }, Modifier.fillMaxWidth(), label = { Text("Your name in the call") }, singleLine = true)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilledTonalButton({ join(link) }, enabled = link.isNotBlank() && Video.call.value == null, modifier = Modifier.heightIn(min = 48.dp)) { Text("Join") }
                OutlinedButton({ scan.launch(ScanOptions().setPrompt("Scan the invite's QR code").setBeepEnabled(false).setOrientationLocked(false)) }, modifier = Modifier.heightIn(min = 48.dp)) { Text("Scan invite") }
            }
            joining?.let { (st, words) ->
                Text(words, color = if (st == "refused") MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface)
                if (st == "knocking" || st == "waiting") TextButton({ Thread { Video.peers?.confLeave() }.start(); Video.joining.value = null }) { Text("Cancel") }
            }
        }
    }
}
