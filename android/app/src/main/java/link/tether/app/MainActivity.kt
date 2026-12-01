package link.tether.app

import android.Manifest
import android.annotation.SuppressLint
import android.companion.AssociationInfo
import android.companion.AssociationRequest
import android.companion.CompanionDeviceManager
import android.content.ComponentName
import android.content.Intent
import android.content.IntentSender
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import androidx.activity.result.contract.ActivityResultContracts.StartIntentSenderForResult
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
        setContent {
            MaterialTheme(if (isSystemInDarkTheme()) darkColorScheme() else lightColorScheme()) {
                Surface(Modifier.fillMaxSize()) { Screen(this) }
            }
        }
    }
    override fun onResume() {
        super.onResume()
        LinkService.messages(this).forgetNames()
        try { LinkService.start(this) } catch (_: Exception) {}
    }
}

private val TEXTS = arrayOf(Manifest.permission.READ_SMS, Manifest.permission.RECEIVE_SMS, Manifest.permission.RECEIVE_MMS,
    Manifest.permission.SEND_SMS, Manifest.permission.READ_CONTACTS)
private val CALLS = arrayOf(Manifest.permission.READ_PHONE_STATE, Manifest.permission.READ_CALL_LOG, Manifest.permission.ANSWER_PHONE_CALLS)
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
    var ask by remember { mutableStateOf<Triple<String, String, CompletableFuture<Boolean>>?>(null) }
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
                ?: throw ProtocolException("Could not reach the computer. Check that both are on the same Wi-Fi and its firewall allows port ${qr.addresses.firstOrNull()?.second ?: 47110}.")
            tls.use { prefs.pair(Pairing.byQr(it, key, qr, LinkService.deviceName(a)), qr.addresses) }
        }
    }
    val perms = rememberLauncherForActivityResult(RequestMultiplePermissions()) { tick++ }
    val assoc = rememberLauncherForActivityResult(StartIntentSenderForResult()) { tick++ }
    fun has(p: Array<String>) = p.all { a.checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED }

    Column(
        Modifier.verticalScroll(rememberScrollState()).safeDrawingPadding().padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text("Tether Link", style = MaterialTheme.typography.headlineMedium)
        key(tick) {
            val paired = prefs.fingerprint != null
            Text(if (paired) LinkService.state else "Not paired with a computer yet")
            if (busy.isNotEmpty()) LinearProgressIndicator(Modifier.fillMaxWidth())
            if (error.isNotEmpty()) Text(error, color = MaterialTheme.colorScheme.error)

            Heading("Permissions")
            Step("Texts and contacts", "Read and send texts, show names", has(TEXTS)) { perms.launch(TEXTS) }
            Step("Calls", "Show callers, answer and decline", has(CALLS)) { perms.launch(CALLS) }
            Step("Bluetooth and notifications", "Fallback connection, status", has(OTHER)) { perms.launch(OTHER) }
            val listener = Settings.Secure.getString(a.contentResolver, "enabled_notification_listeners").orEmpty()
                .contains(ComponentName(a, NotifService::class.java).flattenToString())
            Step("Notification access", "Mirror notifications and reply through Google Messages", listener) {
                a.startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS))
            }
            val pm = a.getSystemService(PowerManager::class.java)
            Step("Run in the background", "Stay connected when the screen is off", pm.isIgnoringBatteryOptimizations(a.packageName)) {
                a.startActivity(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:${a.packageName}")))
            }
            if (!has(TEXTS) || !listener) Column {
                Text("If Android says a setting is restricted: open App info, the ⋮ menu, then \"Allow restricted settings\".",
                    style = MaterialTheme.typography.bodySmall)
                TextButton({ a.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${a.packageName}"))) }) { Text("Open App info") }
            }

            if (!paired) {
                Heading("Pair")
                Text("On your computer, open Tether Link and choose Pair phone.")
                Button({ scan.launch(ScanOptions().setDesiredBarcodeFormats(ScanOptions.QR_CODE).setBeepEnabled(false).setOrientationLocked(false).setPrompt("Scan the code on your computer")) },
                    enabled = busy.isEmpty()) { Text("Scan code") }
                OutlinedTextField(manual, { manual = it }, label = { Text("No camera? Computer's IP address") }, singleLine = true)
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
                }, enabled = busy.isEmpty() && manual.isNotBlank()) { Text("Pair with a 6-digit code") }
            } else {
                Heading("Computer")
                Text(prefs.name)
                if (Build.VERSION.SDK_INT >= 33 && a.packageManager.hasSystemFeature(PackageManager.FEATURE_COMPANION_DEVICE_SETUP)) {
                    val cdm = a.getSystemService(CompanionDeviceManager::class.java)
                    Step("Register as companion device", "May let one-time-code messages through", cdm.myAssociations.isNotEmpty()) {
                        cdm.associate(AssociationRequest.Builder().setSelfManaged(true).setDisplayName(prefs.name).build(), a.mainExecutor,
                            object : CompanionDeviceManager.Callback() {
                                override fun onAssociationPending(i: IntentSender) = assoc.launch(IntentSenderRequest.Builder(i).build())
                                override fun onAssociationCreated(i: AssociationInfo) { tick++ }
                                override fun onFailure(e: CharSequence?) { error = "Companion registration failed: ${e ?: ""}" }
                            })
                    }
                }
                OutlinedButton({
                    thread { runCatching { LinkService.session?.session?.send(kotlinx.serialization.json.buildJsonObject { put("t", kotlinx.serialization.json.JsonPrimitive("unpair")) }) }
                        prefs.unpair(); a.stopService(Intent(a, LinkService::class.java)) }
                }) { Text("Unpair") }
            }
        }
    }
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

@Composable private fun Heading(t: String) = Text(t, style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(top = 8.dp))

@Composable private fun Step(title: String, why: String, done: Boolean, go: () -> Unit) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        Column(Modifier.weight(1f)) { Text(title); Text(why, style = MaterialTheme.typography.bodySmall) }
        if (done) Text("Done", Modifier.padding(12.dp), color = MaterialTheme.colorScheme.primary) else TextButton(go) { Text("Allow") }
    }
}
