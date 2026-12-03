package link.tether.app

import android.Manifest
import android.app.AppOpsManager
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.Alignment
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import android.annotation.SuppressLint
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import kotlinx.coroutines.delay
import link.tether.protocol.*
import java.util.concurrent.CompletableFuture
import kotlin.concurrent.thread

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        Demo.start(this)
        // Video demo scenes open the video screens, which are not reachable from outside the app.
        Demo.scene?.takeIf { it.startsWith("video-") }?.let { v ->
            val to = if (v == "video-contacts" || v == "video-quality") VideoActivity::class.java else VideoCallActivity::class.java
            startActivity(android.content.Intent(this, to).putExtra("demo", v)); finish(); return
        }
        setContent {
            MaterialTheme(if (isSystemInDarkTheme()) DARK else LIGHT) {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) { Screen(this) }
            }
        }
    }
    override fun onResume() {
        super.onResume()
        if (Demo.on) return
        Bt.bounced(this)
        LinkService.messages(this).forgetNames()
        try { LinkService.start(this) } catch (_: Exception) {}
    }
}

private val TEXTS = arrayOf(Manifest.permission.READ_SMS, Manifest.permission.RECEIVE_SMS, Manifest.permission.RECEIVE_MMS,
    Manifest.permission.SEND_SMS, Manifest.permission.READ_CONTACTS)
private val EDIT = arrayOf(Manifest.permission.WRITE_CONTACTS)
private val CALLS = arrayOf(Manifest.permission.READ_PHONE_STATE, Manifest.permission.READ_CALL_LOG, Manifest.permission.ANSWER_PHONE_CALLS,
    Manifest.permission.CALL_PHONE)
private val OTHER = buildList {
    if (Build.VERSION.SDK_INT >= 31) add(Manifest.permission.BLUETOOTH_CONNECT)
    if (Build.VERSION.SDK_INT >= 33) add(Manifest.permission.POST_NOTIFICATIONS)
}.toTypedArray()

@SuppressLint("BatteryLife")
@Composable
private fun Screen(a: MainActivity) {
    val prefs = remember { Prefs(a) }
    var tick by remember { mutableIntStateOf(0) }
    LaunchedEffect(Unit) { while (true) { delay(1000); tick++ } }
    var busy by remember { mutableStateOf("") }
    var error by remember { mutableStateOf("") }
    var ask by remember { mutableStateOf(Demo.ask()) }
    var manual by remember { mutableStateOf("") }

    fun pairing(what: String, f: () -> Unit) {
        busy = what; error = ""
        thread {
            val r = runCatching(f)
            a.runOnUiThread {
                busy = ""; ask = null
                r.onFailure { error = it.message ?: "Could not connect. Are both on the same Wi-Fi?" }
                r.onSuccess { LinkService.start(a) }
            }
        }
    }
    val scan = rememberLauncherForActivityResult(ScanContract()) { r ->
        val text = r.contents ?: return@rememberLauncherForActivityResult
        pairing("Pairing…") {
            val qr = PairQr.parse(text)
            val key = Keys.device()
            val tls = qr.addresses.firstNotNullOfOrNull { runCatching { LinkService.dial(it, key, qr.fingerprint) }.getOrNull() }
                ?: qr.bluetooth?.let { mac ->
                    // No way through on Wi-Fi: pair by Bluetooth instead.
                    a.runOnUiThread { busy = "Pairing by Bluetooth. Confirm the code on both devices." }
                    Bt.bond(a, mac)?.let { throw ProtocolException(if (qr.addresses.isEmpty()) "$it If it keeps failing, forget the Bluetooth pairing on both devices and pair again." else "Could not reach the computer on Wi-Fi. $it") }
                    Bt.dial(a, mac, key, qr.fingerprint)
                }
                ?: throw ProtocolException("Could not reach the computer. Check that both are on the same Wi-Fi and its firewall allows port ${qr.addresses.firstOrNull()?.second ?: 47110}.")
            tls.use { prefs.pair(Pairing.byQr(it, key, qr, LinkService.deviceName(a)), qr.addresses) }
            prefs.bluetooth = qr.bluetooth
        }
    }
    val perms = rememberLauncherForActivityResult(RequestMultiplePermissions()) { r ->
        tick++
        // Reconnect so the computer asks again for what could not be read before.
        if (r.values.any { it }) thread { LinkService.session?.close() }
    }
    fun has(p: Array<String>) = if (Demo.on) Demo.allowed || p !== CALLS else p.all { a.checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED }
    val computerName = if (Demo.on) Demo.computer else prefs.name

    var askUnpair by remember { mutableStateOf(Demo.scene == "unpair") }

    Column(
        Modifier.verticalScroll(rememberScrollState()).safeDrawingPadding().padding(horizontal = 20.dp, vertical = 16.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Box(Modifier.size(40.dp).background(Brush.linearGradient(listOf(Color(0xFF5874FF), Color(0xFF2B3DB5))), RoundedCornerShape(11.dp)), Alignment.Center) {
                Image(painterResource(R.drawable.ic_link), null, Modifier.size(30.dp))
            }
            Text("Tether Link", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
        }
        run {
            // Read so this part redraws every second with fresh permission states, without being rebuilt.
            @Suppress("UNUSED_VARIABLE") val second = tick
            val paired = if (Demo.on) Demo.paired else prefs.fingerprint != null
            val up = if (Demo.on) Demo.connected else LinkService.session != null && LinkService.state.startsWith("Connected")
            Panel(if (up) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surfaceContainer) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Box(Modifier.size(12.dp).background(if (up) Color(0xFF1E9E50) else MaterialTheme.colorScheme.outline, CircleShape))
                    Text(if (up) "Connected" else if (paired) "Not connected" else "Not paired yet", style = MaterialTheme.typography.titleLarge)
                }
                Text(if (paired) (if (Demo.on) Demo.state else LinkService.state) else "Connect this phone to your computer to read and answer texts, notifications and calls there.")
                if (busy.isNotEmpty()) { Text(busy); LinearProgressIndicator(Modifier.fillMaxWidth()) }
                if (error.isNotEmpty()) Text(error, color = MaterialTheme.colorScheme.error)
            }

            if (!paired) Panel {
                Text("Pair with your computer", style = MaterialTheme.typography.titleMedium)
                Text("On the computer, open Tether Link, choose Wi-Fi or Bluetooth, and follow the steps until it shows a code. Then scan it here.")
                Button({ scan.launch(ScanOptions().setDesiredBarcodeFormats(ScanOptions.QR_CODE).setBeepEnabled(false).setOrientationLocked(false).setPrompt("Scan the code on your computer")) },
                    Modifier.fillMaxWidth(), enabled = busy.isEmpty()) { Text("Scan code") }
                HorizontalDivider()
                Text("By Bluetooth", style = MaterialTheme.typography.titleSmall)
                val found = if (Demo.on) emptyList() else Bt.computers(a)
                val shown = if (Demo.on) Demo.computers else found.map(Bt::name)
                val radio = Demo.on || a.getSystemService(android.bluetooth.BluetoothManager::class.java)?.adapter?.isEnabled == true
                Text("Only if you choose Bluetooth on the computer.", style = MaterialTheme.typography.bodySmall)
                Check(Demo.on || Bt.allowed(a), "Nearby devices allowed", "Allow it under Setup below.")
                Check(radio, "Bluetooth is on", "Open Bluetooth settings and turn it on.")
                Check(shown.isNotEmpty(), "Paired with a computer by Bluetooth", "Open Bluetooth settings and stay on that page while the computer looks for this phone.")
                TextButton({ a.startActivity(Intent(Settings.ACTION_BLUETOOTH_SETTINGS)) }) { Text("Open Bluetooth settings") }
                if (shown.isNotEmpty()) Text("Then scan the code above, or tap your computer while it shows its code:", style = MaterialTheme.typography.bodySmall)
                found.forEach { d ->
                    OutlinedButton({
                        pairing("Connecting by Bluetooth. The computer must be showing its code.") {
                            val key = Keys.device()
                            Bt.dial(d, key, null).use { tls ->
                                prefs.pair(Pairing.byCode(tls, key, LinkService.deviceName(a)) { n, code ->
                                    val f = CompletableFuture<Boolean>()
                                    a.runOnUiThread { ask = Triple(n, code, f) }
                                    f.get()
                                }, emptyList())
                            }
                        }
                    }, Modifier.fillMaxWidth(), enabled = busy.isEmpty()) { Text(Bt.name(d)) }
                }
                if (Demo.on) shown.forEach { OutlinedButton({}, Modifier.fillMaxWidth()) { Text(it) } }
                HorizontalDivider()
                Text("By address", style = MaterialTheme.typography.titleSmall)
                OutlinedTextField(manual, { manual = it }, Modifier.fillMaxWidth(), label = { Text("Address shown on the computer") }, singleLine = true)
                OutlinedButton({
                    pairing("Pairing…") {
                        val host = manual.trim().substringBeforeLast(':', manual.trim())
                        val addr = host to (manual.trim().substringAfterLast(':', "").toIntOrNull() ?: 47110)
                        val key = Keys.device()
                        LinkService.dial(addr, key, null).use { tls ->
                            val p = Pairing.byCode(tls, key, LinkService.deviceName(a)) { n, code ->
                                val f = CompletableFuture<Boolean>()
                                a.runOnUiThread { ask = Triple(n, code, f) }
                                f.get()
                            }
                            prefs.pair(p, listOf(addr))
                        }
                    }
                }, Modifier.fillMaxWidth(), enabled = busy.isEmpty() && manual.isNotBlank()) { Text("Pair with a 6-digit code") }
            }

            val listener = if (Demo.on) Demo.allowed else Settings.Secure.getString(a.contentResolver, "enabled_notification_listeners").orEmpty()
                .contains(ComponentName(a, NotifService::class.java).flattenToString())
            val battery = Demo.on || a.getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(a.packageName)
            // Android only lets the user take a permission back in App info.
            val appInfo = { a.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${a.packageName}"))) }
            val steps = listOf(
                Todo("Texts and contacts", "Read and send texts, and show names", has(TEXTS), appInfo) { perms.launch(TEXTS) },
                Todo("Edit contacts", "Add, change and delete contacts and their pictures from the computer", has(EDIT), appInfo) { perms.launch(EDIT) },
                Todo("Calls", "Show callers and recent calls; answer, decline and place calls", has(CALLS), appInfo) { perms.launch(CALLS) },
                Todo("Nearby devices and alerts", "Connect by Bluetooth and show the connection status", has(OTHER), appInfo) { perms.launch(OTHER) },
                Todo("Notification access", "Show notifications on the computer and reply through Google Messages", listener,
                    { a.startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)) }) {
                    a.startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS))
                },
                Todo("Run in the background", "Stay connected when the screen is off", battery,
                    { a.startActivity(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)) }) {
                    a.startActivity(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:${a.packageName}")))
                },
            )
            val done = steps.count { it.done }
            Panel {
                Text("Setup", style = MaterialTheme.typography.titleMedium)
                Text(if (done == steps.size) "Everything is allowed." else "$done of ${steps.size} allowed. Each is optional, but its feature is off until it is allowed.",
                    color = if (done == steps.size) MaterialTheme.colorScheme.onSurface else warn())
                LinearProgressIndicator({ done / steps.size.toFloat() }, Modifier.fillMaxWidth())
                steps.forEach { Step(it) }
                if (!has(TEXTS) || !listener) Column {
                    Text("If Android says a setting is restricted: open App info, the ⋮ menu, then \"Allow restricted settings\".", style = MaterialTheme.typography.bodySmall)
                    TextButton({ a.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${a.packageName}"))) }) { Text("Open App info") }
                }
            }
            val inCall = if (Demo.on) Demo.allowed else a.getSystemService(AppOpsManager::class.java)
                .unsafeCheckOpNoThrow("android:manage_ongoing_calls", android.os.Process.myUid(), a.packageName) == AppOpsManager.MODE_ALLOWED
            Panel {
                Text("Video calls", style = MaterialTheme.typography.titleMedium)
                Text("Call people who use Tether Link on their computer or Android phone, directly and encrypted end to end. No account.")
                OutlinedButton({ a.startActivity(Intent(a, VideoActivity::class.java)) }, Modifier.fillMaxWidth(), enabled = !Demo.on) { Text("Open video calls") }
            }
            if (paired) CallAudio(a, prefs)
            Panel {
                Text("In-call controls", style = MaterialTheme.typography.titleMedium)
                Text(if (inCall) "✓  Ready: speaker, mute, hold and keypad can be used from the computer."
                    else "!  Not set up. Optional: speaker, mute, hold and keypad from the computer. Needs a one-time setup over USB; see the test guide.",
                    color = if (inCall) MaterialTheme.colorScheme.primary else warn())
            }
            if (paired) Panel {
                Text("Computer", style = MaterialTheme.typography.titleMedium)
                Text(computerName)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton({ askUnpair = true }) { Text("Unpair") }
                    // Stops Tether Link on this phone until it is opened again, as the notification's Quit does.
                    OutlinedButton({ a.startService(Intent(a, LinkService::class.java).setAction(LinkService.QUIT)); a.finishAndRemoveTask() }) { Text("Quit Tether Link") }
                }
            }
            Text("Version ${a.packageManager.getPackageInfo(a.packageName, 0).versionName}. Free software, GPL-3.0. No account, no cloud, no tracking.",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
    if (askUnpair) AlertDialog(
        onDismissRequest = { askUnpair = false },
        title = { Text("Unpair from $computerName?") },
        text = { Text("If it is connected, the computer also deletes its copy of your messages. Nothing on this phone is deleted.") },
        confirmButton = { TextButton({
            askUnpair = false
            if (!Demo.on) thread { runCatching { LinkService.session?.session?.send(kotlinx.serialization.json.buildJsonObject { put("t", kotlinx.serialization.json.JsonPrimitive("unpair")) }) }
                prefs.unpair(); a.stopService(Intent(a, LinkService::class.java)) }
        }) { Text("Unpair") } },
        dismissButton = { TextButton({ askUnpair = false }) { Text("Cancel") } },
    )
    ask?.let { (n, code, f) ->
        AlertDialog(
            onDismissRequest = { f.complete(false); ask = null },
            title = { Text("Does $n show this code?") },
            text = { Text(code.chunked(3).joinToString(" "), style = MaterialTheme.typography.displaySmall) },
            confirmButton = { TextButton({ f.complete(true); ask = null }) { Text("They match") } },
            dismissButton = { TextButton({ f.complete(false); ask = null }) { Text("Cancel") } },
        )
    }
}

private val LIGHT = lightColorScheme(
    primary = Color(0xFF3B50D6), onPrimary = Color.White, primaryContainer = Color(0xFFE0E5FF), onPrimaryContainer = Color(0xFF111B52),
    background = Color(0xFFF5F6FA), surface = Color.White, surfaceContainer = Color.White, surfaceVariant = Color(0xFFECEEF6),
)
private val DARK = darkColorScheme(
    primary = Color(0xFF8FA0FF), onPrimary = Color(0xFF0D1230), primaryContainer = Color(0xFF2A3364), onPrimaryContainer = Color(0xFFE0E5FF),
    background = Color(0xFF12141C), surface = Color(0xFF191C27), surfaceContainer = Color(0xFF191C27), surfaceVariant = Color(0xFF262B3A),
)

private class Todo(val title: String, val why: String, val done: Boolean, val change: () -> Unit, val go: () -> Unit)

/** Yellow, for what is not allowed or not on. */
@Composable private fun warn() = if (isSystemInDarkTheme()) Color(0xFFFFBD73) else Color(0xFF95480B)

@Composable private fun Panel(color: Color = MaterialTheme.colorScheme.surfaceContainer, inner: @Composable ColumnScope.() -> Unit) =
    Surface(Modifier.fillMaxWidth(), RoundedCornerShape(18.dp), color) {
        Column(Modifier.padding(18.dp), Arrangement.spacedBy(10.dp), content = inner)
    }

/** Where to turn on Calls and Audio for the computer, and whether they are on now. */
@SuppressLint("MissingPermission")
@Composable private fun CallAudio(a: MainActivity, prefs: Prefs) {
    if (Demo.on) return Panel {
        Text("Call audio on the computer", style = MaterialTheme.typography.titleMedium)
        Text("This phone is paired by Bluetooth with “${Demo.computer}”. These switches are in its Bluetooth settings on this phone.")
        Feature(Demo.allowed, "Calls", "Answer and talk through the computer's microphone and speakers", "On", "Off, or the computer is not nearby", "Turn on", {}, {})
        Feature(Demo.allowed, "Audio", "Optional. Plays the phone's sounds on the computer", "On", "Off", "Turn on", {}, {})
    }
    var states by remember { mutableStateOf<Pair<Int, Int>?>(null) }
    var tick by remember { mutableIntStateOf(0) }
    val dev = remember(tick) { Bt.computer(a, prefs.bluetooth) }.let { d -> remember(d?.address) { d } }
    // Asked again whenever the screen returns, since the user changes these in Settings.
    DisposableEffect(Unit) {
        val obs = androidx.lifecycle.LifecycleEventObserver { _, e -> if (e == androidx.lifecycle.Lifecycle.Event.ON_RESUME) tick++ }
        a.lifecycle.addObserver(obs)
        onDispose { a.lifecycle.removeObserver(obs) }
    }
    // Asked again every few seconds too, keeping the last answer on screen meanwhile so nothing flickers.
    LaunchedEffect(Unit) { while (true) { delay(5000); tick++ } }
    LaunchedEffect(dev, tick) {
        val ad = a.getSystemService(android.bluetooth.BluetoothManager::class.java)?.adapter
        if (dev == null || ad == null || !Bt.allowed(a)) { states = null; return@LaunchedEffect }
        fun ask(profile: Int, got: (Int) -> Unit) = ad.getProfileProxy(a, object : android.bluetooth.BluetoothProfile.ServiceListener {
            override fun onServiceConnected(p: Int, proxy: android.bluetooth.BluetoothProfile) { got(proxy.getConnectionState(dev)); ad.closeProfileProxy(p, proxy) }
            override fun onServiceDisconnected(p: Int) {}
        }, profile)
        var calls = -1
        ask(android.bluetooth.BluetoothProfile.HEADSET) { calls = it; ask(android.bluetooth.BluetoothProfile.A2DP) { media -> states = calls to media } }
    }
    val name = dev?.let(Bt::name) ?: prefs.name
    val on = android.bluetooth.BluetoothProfile.STATE_CONNECTED
    Panel {
        Text("Call audio on the computer", style = MaterialTheme.typography.titleMedium)
        if (dev == null) {
            Text("To talk through the computer's microphone and speakers, pair this phone with $name by Bluetooth first. Wi-Fi alone cannot carry call audio.")
            OutlinedButton({ Bt.openDetails(a, null) }) { Text("Open Bluetooth settings") }
        } else {
            Text("This phone is paired by Bluetooth with “$name”. These switches are in its Bluetooth settings on this phone.")
            val open = { if (!Bt.openDetails(a, dev)) android.widget.Toast.makeText(a, "Tap the gear next to “$name”, then turn Calls and Audio on or off.", android.widget.Toast.LENGTH_LONG).show() }
            if (states == null) Text("Checking…", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            else {
                Feature(states?.first == on, "Calls", "Answer and talk through the computer's microphone and speakers", "On", "Off, or the computer is not nearby", "Turn on", open, open)
                Feature(states?.second == on, "Audio", "Optional. Plays the phone's sounds on the computer", "On", "Off", "Turn on", open, open)
            }
        }
    }
}

@Composable private fun Check(ok: Boolean, what: String, otherwise: String) = Column {
    Text((if (ok) "✓  " else "!  ") + what, color = if (ok) MaterialTheme.colorScheme.primary else warn())
    if (!ok) Text(otherwise, Modifier.padding(start = 22.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable private fun Step(t: Todo) = Feature(t.done, t.title, t.why, "Allowed", "Not allowed", "Allow", t.go, t.change)

/** One feature: what it is, whether it is on, in yellow when not, and where to change it. */
@Composable private fun Feature(on: Boolean, title: String, why: String, yes: String, no: String, turnOn: String, go: () -> Unit, change: () -> Unit) {
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(title, fontWeight = FontWeight.Medium, color = if (on) MaterialTheme.colorScheme.onSurface else warn())
            Text(why, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(if (on) "✓  $yes" else "!  $no", style = MaterialTheme.typography.labelLarge, color = if (on) MaterialTheme.colorScheme.primary else warn())
        }
        if (on) TextButton(change) { Text("Change") } else FilledTonalButton(go) { Text(turnOn) }
    }
}
