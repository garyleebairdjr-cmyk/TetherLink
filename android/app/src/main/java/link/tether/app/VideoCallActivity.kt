package link.tether.app

import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.delay
import org.webrtc.RendererCommon
import org.webrtc.SurfaceViewRenderer
import kotlin.math.roundToInt

/** The incoming-call screen (over the lock screen) and the call itself. */
class VideoCallActivity : ComponentActivity() {
    override fun onCreate(b: Bundle?) {
        super.onCreate(b)
        enableEdgeToEdge()
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        setContent { MaterialTheme(darkColorScheme()) { Screen(this) } }
    }
    override fun onNewIntent(i: Intent) { super.onNewIntent(i); setIntent(i) }
    companion object { const val ANSWER = "link.tether.app.VIDEO_ANSWER" }
}

@Composable
private fun Screen(a: VideoCallActivity) {
    val incoming by Video.incoming
    val call by Video.call
    var answering by remember { mutableStateOf<Boolean?>(null) }
    val perms = rememberLauncherForActivityResult(RequestMultiplePermissions()) { r ->
        val audioOnly = answering ?: return@rememberLauncherForActivityResult
        answering = null
        if (r[android.Manifest.permission.RECORD_AUDIO] == true) Video.accept(audioOnly || r[android.Manifest.permission.CAMERA] != true)
        else { Video.say("A call needs the microphone."); Video.decline() }
    }
    fun answer(audioOnly: Boolean) {
        val need = callPermissions(if (audioOnly) "audio" else "video")
        if (need.all { a.checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED }) Video.accept(audioOnly)
        else { answering = audioOnly; perms.launch(need) }
    }
    // Answered from the notification's button.
    LaunchedEffect(Unit) { if (a.intent?.action == VideoCallActivity.ANSWER && Video.incoming.value != null) { a.intent.action = null; answer(Video.incoming.value!!.kind == "audio") } }
    LaunchedEffect(incoming, call) { if (incoming == null && call == null) { delay(800); if (Video.incoming.value == null && Video.call.value == null) a.finish() } }
    Box(Modifier.fillMaxSize().background(Color(0xFF10131D))) {
        when {
            call != null -> InCall(call!!)
            incoming != null -> Ringing(incoming!!, ::answer)
            else -> Text("Call ended", Modifier.align(Alignment.Center), color = Color.White)
        }
    }
}

@Composable
private fun Ringing(i: VCall, answer: (Boolean) -> Unit) {
    // A soft pulse, unless the system asks for less motion.
    var on by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { while (true) { delay(700); on = !on } }
    Column(Modifier.fillMaxSize().background(if (on) Color(0xFF2F3F9A) else Color(0xFF1B2033)).safeDrawingPadding().padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
        Text(i.name, color = Color.White, fontSize = 34.sp, fontWeight = FontWeight.SemiBold)
        Text(if (i.kind == "audio") "Audio call · Tether Link contact" else "Video call · Tether Link contact", color = Color.White.copy(alpha = .85f))
        Spacer(Modifier.height(48.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            Big("Decline", Color(0xFFD33F3F)) { Video.decline() }
            if (i.kind != "audio") Big("Audio only", Color(0xFF1B8A45)) { answer(true) }
            Big(if (i.kind == "audio") "Answer" else "Answer video", Color(0xFF1B8A45)) { answer(i.kind == "audio") }
        }
    }
}

@Composable
private fun Big(label: String, color: Color, go: () -> Unit) =
    Button(go, Modifier.sizeIn(minWidth = 96.dp, minHeight = 72.dp), colors = ButtonDefaults.buttonColors(containerColor = color), shape = RoundedCornerShape(22.dp)) { Text(label, fontSize = 16.sp) }

@Composable
private fun Renderer(sink: CallEngine.Sink, mirror: Boolean, modifier: Modifier) {
    val egl = CallEngine.egl ?: return Box(modifier)
    AndroidView(
        factory = { c -> SurfaceViewRenderer(c).apply {
            init(egl.eglBaseContext, null); setScalingType(RendererCommon.ScalingType.SCALE_ASPECT_FIT); setMirror(mirror); setEnableHardwareScaler(true)
            sink.to = this
        } },
        update = { it.setMirror(mirror) },
        onRelease = { sink.to = null; it.release() },
        modifier = modifier,
    )
}

@Composable
private fun InCall(c: VCall) {
    var mic by remember { mutableStateOf(CallEngine.micOn) }
    var cam by remember { mutableStateOf(CallEngine.camOn && c.kind == "video") }
    var speaker by remember { mutableStateOf(CallEngine.speakerOn) }
    var front by remember { mutableStateOf(true) }
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    var offset by remember { mutableStateOf(IntOffset(0, 0)) }
    LaunchedEffect(Unit) { while (true) { delay(1000); now = System.currentTimeMillis() } }
    val video = c.kind == "video"
    Box(Modifier.fillMaxSize()) {
        if (video && c.remoteCam && c.phase == "connected") Renderer(CallEngine.remoteSink, false, Modifier.fillMaxSize().semantics { contentDescription = "${c.name}'s camera" })
        else Column(Modifier.align(Alignment.Center), horizontalAlignment = Alignment.CenterHorizontally) {
            Text(c.name, color = Color.White, fontSize = 30.sp)
            Text(if (c.phase != "connected") c.words else if (!c.remoteCam && video) "${c.name}'s camera is off" else "", color = Color.White.copy(alpha = .8f))
        }
        Column(Modifier.align(Alignment.TopStart).safeDrawingPadding().padding(16.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("🔒 Encrypted", color = Color.White, modifier = Modifier.background(Color(0x33FFFFFF), RoundedCornerShape(99.dp)).padding(horizontal = 10.dp, vertical = 3.dp)
                    .semantics { contentDescription = "Encrypted end to end with keys only your two devices have" })
                Text(c.name, color = Color.White, fontWeight = FontWeight.SemiBold)
            }
            val secs = if (c.since > 0) (now - c.since) / 1000 else 0
            Text(if (c.phase == "connected" && !c.hold && c.words == "Connected") "%d:%02d".format(secs / 60, secs % 60) else c.words, color = Color.White)
            if (!c.remoteMic && c.phase == "connected") Text("${c.name} is muted", color = Color.White.copy(alpha = .8f))
        }
        if (video && cam) Box(Modifier.align(Alignment.TopEnd).safeDrawingPadding().padding(16.dp).offset { offset }
            .size(110.dp, 160.dp).clip(RoundedCornerShape(12.dp))
            .pointerInput(Unit) { detectDragGestures { ch, d -> ch.consume(); offset = IntOffset((offset.x + d.x).roundToInt(), (offset.y + d.y).roundToInt()) } }) {
            Renderer(CallEngine.localSink, front, Modifier.fillMaxSize().semantics { contentDescription = "Your camera, drag to move" })
        }
        Row(Modifier.align(Alignment.BottomCenter).fillMaxWidth().background(Color(0x66000000)).navigationBarsPadding().padding(12.dp),
            horizontalArrangement = Arrangement.SpaceEvenly) {
            Ctl(if (mic) "Mute" else "Unmute", !mic) { mic = !mic; CallEngine.mute(!mic); Video.sendState(cam, mic) }
            if (video) Ctl(if (cam) "Camera off" else "Camera on", !cam) { cam = !cam; CallEngine.camera(cam); Video.sendState(cam, mic) }
            if (video && cam) Ctl("Flip", false) { CallEngine.switchCamera(); front = !front }
            Ctl(if (speaker) "Speaker" else "Earpiece", false) { speaker = !speaker; CallEngine.speaker(speaker) }
            Ctl("Share", false, enabled = false) {}
            Button({ Video.hangUp() }, Modifier.sizeIn(minWidth = 72.dp, minHeight = 56.dp), colors = ButtonDefaults.buttonColors(containerColor = Color(0xFFD33F3F))) { Text("Hang up") }
        }
    }
}

@Composable
private fun Ctl(label: String, on: Boolean, enabled: Boolean = true, go: () -> Unit) =
    FilledTonalButton(go, Modifier.sizeIn(minWidth = 56.dp, minHeight = 56.dp), enabled = enabled,
        colors = if (on) ButtonDefaults.filledTonalButtonColors(containerColor = Color.White, contentColor = Color(0xFF10131D)) else ButtonDefaults.filledTonalButtonColors()) {
        Text(label, fontSize = 12.sp)
    }
