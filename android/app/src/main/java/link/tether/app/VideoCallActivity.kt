package link.tether.app

import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.media.projection.MediaProjectionManager
import android.os.Bundle
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.graphics.Brush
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
        VideoDemo.start(this)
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
            call != null && call!!.group -> GroupCallScreen(call!!) { sink, mirror, m, top -> Renderer(sink, mirror, m, top) }
            call != null -> InCall(call!!)
            incoming != null -> Ringing(incoming!!, ::answer)
            else -> Text("Call ended", Modifier.align(Alignment.Center), color = Color.White)
        }
        // Notes during a call (the camera paused for a slow connection, the host muted everyone…):
        // shown here, over the call, below its top line.
        val msg by Video.message
        val snack = remember { SnackbarHostState() }
        LaunchedEffect(msg) { if (msg.isNotEmpty()) { snack.showSnackbar(msg); Video.message.value = "" } }
        SnackbarHost(snack, Modifier.align(Alignment.TopCenter).safeDrawingPadding().padding(top = 96.dp, start = 12.dp, end = 12.dp))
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
        val conf = i.conf
        if (conf != null) {
            val names = (conf["names"] as? kotlinx.serialization.json.JsonArray)?.map { (it as kotlinx.serialization.json.JsonPrimitive).content } ?: emptyList()
            Text("Invites you to a group call" + (if (names.isNotEmpty()) ": " + names.joinToString(", ") else ""), color = Color.White.copy(alpha = .85f))
        } else Text(if (i.kind == "audio") "Audio call · Tether Link contact" else "Video call · Tether Link contact", color = Color.White.copy(alpha = .85f))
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
    Button(go, Modifier.sizeIn(minWidth = 96.dp, minHeight = 72.dp), colors = ButtonDefaults.buttonColors(containerColor = color, contentColor = Color.White), shape = RoundedCornerShape(22.dp)) { Text(label, fontSize = 16.sp) }

/** Draws one incoming or local track. [onTop]: a small tile over another picture (SurfaceViews
 *  need to be told, or the one below can hide it). [size] hears the picture's size. */
@Composable
private fun Renderer(sink: CallEngine.Sink, mirror: Boolean, modifier: Modifier, onTop: Boolean = false, size: ((Int, Int) -> Unit)? = null) {
    // The engine (and its EGL context) may start after this is first drawn, on an outgoing call:
    // wait for it, or the view would stay empty for the whole call.
    var ready by remember { mutableStateOf(CallEngine.egl) }
    LaunchedEffect(Unit) { while (ready == null) { delay(100); ready = CallEngine.egl } }
    val egl = ready ?: return Box(modifier)
    AndroidView(
        factory = { c -> SurfaceViewRenderer(c).apply {
            val events = size?.let { f -> object : RendererCommon.RendererEvents {
                override fun onFirstFrameRendered() {}
                override fun onFrameResolutionChanged(w: Int, h: Int, rot: Int) { post { if (rot % 180 == 0) f(w, h) else f(h, w) } }
            } }
            init(egl.eglBaseContext, events); setScalingType(RendererCommon.ScalingType.SCALE_ASPECT_FIT); setMirror(mirror); setEnableHardwareScaler(true)
            if (onTop) setZOrderMediaOverlay(true)
            sink.to = this
        } },
        update = { it.setMirror(mirror) },
        // Another view may already draw this track (the camera moving into a tile): leave it alone.
        onRelease = { if (sink.to === it) sink.to = null; it.release() },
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
    var details by remember { mutableStateOf(VideoDemo.details) }
    LaunchedEffect(Unit) { while (true) { delay(1000); now = System.currentTimeMillis() } }
    val video = c.kind == "video"
    val ctx = LocalContext.current
    var viewing by remember { mutableStateOf(true) }
    LaunchedEffect(c.remoteShare) { if (c.remoteShare == "on") viewing = true }
    val showShare = c.remoteShare == "on" && viewing
    // Fit to screen (1) or Fit to width (2), pressed below; the viewer zooms to it.
    val shareFit = remember { mutableIntStateOf(0) }
    // The system's consent sheet: nothing is captured unless it says yes.
    val consent = rememberLauncherForActivityResult(StartActivityForResult()) { r -> Video.shareConsent(if (r.resultCode == Activity.RESULT_OK) r.data else null) }
    fun share() {
        when (c.share) {
            "on" -> Video.stopShare()
            "off" -> { Video.askShare(); consent.launch(ctx.getSystemService(MediaProjectionManager::class.java).createScreenCaptureIntent()) }
        }
    }
    Box(Modifier.fillMaxSize()) {
        if (showShare) ShareViewer(c, shareFit)
        else if (video && c.remoteCam && c.phase == "connected") Renderer(CallEngine.remoteSink, false, Modifier.fillMaxSize().semantics { contentDescription = "${c.name}'s camera" })
        else Column(Modifier.align(Alignment.Center), horizontalAlignment = Alignment.CenterHorizontally) {
            Text(c.name, color = Color.White, fontSize = 30.sp)
            Text(if (c.phase != "connected") c.words else if (c.remoteSlow && video) "${c.name}'s pictures are paused: the connection is too slow. Sound continues."
                else if (!c.remoteCam && video) "${c.name}'s camera is off" else "", color = Color.White.copy(alpha = .8f))
        }
        // While their screen fills this one, their camera is a small tile with their name.
        if (showShare && video && c.remoteCam) Box(Modifier.align(Alignment.TopStart).safeDrawingPadding().padding(top = 72.dp, start = 16.dp).size(120.dp, 90.dp).clip(RoundedCornerShape(10.dp))) {
            Renderer(CallEngine.remoteSink, false, Modifier.fillMaxSize().semantics { contentDescription = "${c.name}'s camera" }, onTop = true)
            Text(c.name, color = Color.White, fontSize = 11.sp, modifier = Modifier.align(Alignment.BottomStart).background(Color(0xAA000000)).padding(horizontal = 4.dp))
        }
        // A shade behind the words at the top, so they stay readable over a light picture.
        Box(Modifier.align(Alignment.TopStart).fillMaxWidth().height(150.dp).background(Brush.verticalGradient(listOf(Color(0x99000000), Color.Transparent))))
        Column(Modifier.align(Alignment.TopStart).safeDrawingPadding().padding(16.dp)) {
            if (c.share == "on") Row(Modifier.background(Color(0xFFC62828), RoundedCornerShape(8.dp)).padding(horizontal = 10.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("You are sharing your screen", color = Color.White, fontWeight = FontWeight.SemiBold)
                Spacer(Modifier.width(8.dp))
                TextButton({ Video.stopShare() }) { Text("Stop", color = Color.White) }
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("🔒 Encrypted", color = Color.White, modifier = Modifier.background(Color(0x33FFFFFF), RoundedCornerShape(99.dp)).padding(horizontal = 10.dp, vertical = 3.dp)
                    .semantics { contentDescription = "Encrypted end to end with keys only your two devices have" })
                Text(c.name, color = Color.White, fontWeight = FontWeight.SemiBold)
            }
            val secs = if (c.since > 0) (now - c.since) / 1000 else 0
            Text(if (c.phase == "connected" && !c.hold && c.words.startsWith("Connected")) "%d:%02d".format(secs / 60, secs % 60) + (if (c.words == "Connected") "" else " · " + c.words) else c.words, color = Color.White)
            if (!c.remoteMic && c.phase == "connected") Text("${c.name} is muted", color = Color.White.copy(alpha = .8f))
            if (c.shareNote.isNotEmpty() && (c.remoteShare == "asking" || now - c.noteAt < 6000)) Text(c.shareNote, color = Color.White,
                modifier = Modifier.padding(top = 6.dp).background(Color(0xCC000000), RoundedCornerShape(99.dp)).padding(horizontal = 12.dp, vertical = 6.dp))
            if (c.remoteShare == "on" && !viewing) FilledTonalButton({ viewing = true }, Modifier.padding(top = 6.dp)) { Text("${c.name} is sharing their screen · View") }
        }
        // Below the red "You are sharing" bar while sharing: a picture drawn on top would hide its Stop button.
        if (video && cam) Box(Modifier.align(Alignment.TopEnd).safeDrawingPadding().padding(start = 16.dp, end = 16.dp, bottom = 16.dp, top = if (c.share == "on") 72.dp else 16.dp).offset { offset }
            .size(110.dp, 160.dp).clip(RoundedCornerShape(12.dp))
            .pointerInput(Unit) { detectDragGestures { ch, d -> ch.consume(); offset = IntOffset((offset.x + d.x).roundToInt(), (offset.y + d.y).roundToInt()) } }) {
            Renderer(CallEngine.localSink, front, Modifier.fillMaxSize().semantics { contentDescription = "Your camera, drag to move" }, onTop = true)
        }
        Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth().background(Color(0x66000000)).navigationBarsPadding().padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (showShare) Text("${c.name}'s screen", color = Color.White, fontSize = 13.sp, modifier = Modifier.align(Alignment.CenterHorizontally))
        if (showShare) Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally), verticalAlignment = Alignment.CenterVertically) {
            OutlinedButton({ shareFit.value = 1 }) { Text("Fit to screen", fontSize = 12.sp, color = Color.White) }
            OutlinedButton({ shareFit.value = 2 }) { Text("Fit to width", fontSize = 12.sp, color = Color.White) }
            Button({ viewing = false }) { Text("Stop viewing", fontSize = 12.sp) }
        }
        // Wraps onto a second line on narrow screens, so Hang up is always there.
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Ctl(if (mic) "Mute" else "Unmute", !mic) { mic = !mic; CallEngine.mute(!mic); Video.sendState(cam, mic) }
            if (video) Ctl(if (cam) "Camera off" else "Camera on", !cam) { cam = !cam; CallEngine.camera(cam); Video.sendState(cam, mic) }
            if (video && cam) Ctl("Flip", false) { CallEngine.switchCamera(); front = !front }
            Ctl(if (speaker) "Speaker" else "Earpiece", false) { speaker = !speaker; CallEngine.speaker(speaker) }
            Ctl(when (c.share) { "on" -> "Stop sharing"; "asking" -> "Choosing…"; else -> "Share" }, c.share == "on", enabled = c.phase == "connected" && c.share != "asking") { share() }
            Ctl("Add people", false, enabled = c.phase == "connected") { Video.startGroup(c.room) }
            Ctl("Details", details) { details = true }
            Button({ Video.hangUp() }, Modifier.sizeIn(minWidth = 72.dp, minHeight = 56.dp), colors = ButtonDefaults.buttonColors(containerColor = Color(0xFFD33F3F), contentColor = Color.White)) { Text("Hang up") }
        }
        }
    }
    if (details) CallDetailsSheet({ c.name }) { details = false }
}

@Composable
private fun Ctl(label: String, on: Boolean, enabled: Boolean = true, go: () -> Unit) =
    FilledTonalButton(go, Modifier.sizeIn(minWidth = 56.dp, minHeight = 56.dp), enabled = enabled,
        colors = if (on) ButtonDefaults.filledTonalButtonColors(containerColor = Color.White, contentColor = Color(0xFF10131D)) else ButtonDefaults.filledTonalButtonColors()) {
        Text(label, fontSize = 12.sp)
    }

/**
 * The other side's shared screen: pinch to zoom (up to 5×), drag to pan, double-tap to switch
 * between the whole picture and its width. [fit] is set by the Fit buttons (1 screen, 2 width).
 * The view is sized to the picture's own shape, because a SurfaceViewRenderer fills (and crops)
 * whatever size it is given.
 */
@Composable
private fun ShareViewer(c: VCall, fit: MutableIntState) {
    var scale by remember { mutableFloatStateOf(1f) }
    var off by remember { mutableStateOf(Offset.Zero) }
    var frame by remember { mutableStateOf(16 to 9) }
    val density = LocalDensity.current
    BoxWithConstraints(Modifier.fillMaxSize().background(Color.Black).clipToBounds(), contentAlignment = Alignment.Center) {
        val cw = constraints.maxWidth.toFloat(); val ch = constraints.maxHeight.toFloat()
        val fa = frame.first.toFloat() / frame.second.coerceAtLeast(1)
        // The whole picture on screen, keeping its shape.
        val (bw, bh) = if (fa > cw / ch) cw to cw / fa else ch * fa to ch
        val widthScale = maxOf(1f, cw / bw)
        val w = bw * scale; val h = bh * scale
        fun clamp(o: Offset, s: Float) = Offset(
            o.x.coerceIn(-maxOf(0f, bw * s - cw) / 2, maxOf(0f, bw * s - cw) / 2),
            o.y.coerceIn(-maxOf(0f, bh * s - ch) / 2, maxOf(0f, bh * s - ch) / 2))
        fun zoomTo(s: Float) { scale = s; off = clamp(Offset(0f, Float.MAX_VALUE), s) } // from the top of the picture
        LaunchedEffect(fit.intValue) { when (fit.intValue) { 1 -> zoomTo(1f); 2 -> zoomTo(widthScale) }; fit.intValue = 0 }
        Box(Modifier.fillMaxSize()
            .pointerInput(cw, ch, bw, bh) { detectTransformGestures { _, pan, zoom, _ -> val s = (scale * zoom).coerceIn(1f, 5f); scale = s; off = clamp(off + pan, s) } }
            .pointerInput(widthScale) { detectTapGestures(onDoubleTap = { zoomTo(if (scale == 1f) (if (widthScale > 1.01f) widthScale else 2f) else 1f) }) },
            contentAlignment = Alignment.Center) {
            with(density) {
                Renderer(CallEngine.screenSink, false, Modifier.requiredSize(w.toDp(), h.toDp()).offset { IntOffset(off.x.roundToInt(), off.y.roundToInt()) }
                    .semantics { contentDescription = "${c.name}'s screen. Pinch to zoom, double-tap to switch between the whole screen and its width." }, size = { fw, fh -> frame = fw to fh })
            }
        }
    }
}
