package link.tether.app

import android.Manifest
import android.content.ClipData
import android.content.Intent
import android.content.pm.PackageManager
import android.database.ContentObserver
import android.graphics.Bitmap
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.telephony.TelephonyManager
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withLink
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import link.tether.protocol.Ui
import kotlin.concurrent.thread

val TEXTS = arrayOf(Manifest.permission.READ_SMS, Manifest.permission.RECEIVE_SMS, Manifest.permission.RECEIVE_MMS,
    Manifest.permission.SEND_SMS, Manifest.permission.READ_CONTACTS)

/** The Chats tab's state: the list, what is being sent, and a counter that moves when texts change. */
class ChatModel(private val a: ComponentActivity) {
    var threads by mutableStateOf<List<ChatThread>>(emptyList())
    var loaded by mutableStateOf(false)
    var version by mutableIntStateOf(0)
    val pending = mutableStateListOf<Pending>().apply { if (Demo.on) addAll(DemoChats.pending()) }
    val allowed get() = Demo.on || a.checkSelfPermission(Manifest.permission.READ_SMS) == PackageManager.PERMISSION_GRANTED
    private var nextCid = 1L

    suspend fun reload() {
        if (!allowed) { threads = emptyList(); loaded = true; return }
        threads = withContext(Dispatchers.IO) { runCatching { ChatData.threads(a) }.getOrDefault(threads) }
        loaded = true
    }
    fun changed() { version++ }

    /** Sends in the background; the message shows as "Sending…" until the phone answers. */
    fun send(thread: Long, addresses: List<String>, text: String, mode: String, done: (Long) -> Unit = {}) {
        val p = Pending(nextCid++, thread, text, "pending", "", System.currentTimeMillis())
        pending += p
        thread {
            val (state, error) = runCatching { ChatData.send(a, thread, addresses, text, mode) }.getOrElse { "failed" to (it.message ?: "Could not send") }
            a.runOnUiThread {
                val i = pending.indexOfFirst { it.cid == p.cid }
                if (i >= 0) { if (state == "sent") pending.removeAt(i) else pending[i] = p.copy(state = state, error = error) }
                changed()
                done(p.cid)
            }
        }
    }
}

/** Watches the phone's message store while the app is open, so the list and chats stay current. */
@Composable
fun WatchTexts(model: ChatModel) {
    val c = LocalContext.current
    DisposableEffect(model.allowed) {
        if (Demo.on || !model.allowed) return@DisposableEffect onDispose {}
        val h = Handler(Looper.getMainLooper())
        val bump = Runnable { model.changed() }
        val o = object : ContentObserver(h) { override fun onChange(self: Boolean) { h.removeCallbacks(bump); h.postDelayed(bump, 300) } }
        c.contentResolver.registerContentObserver(Uri.parse("content://mms-sms/"), true, o)
        onDispose { c.contentResolver.unregisterContentObserver(o); h.removeCallbacks(bump) }
    }
    LaunchedEffect(model.version, model.allowed) { model.reload() }
}

@OptIn(ExperimentalFoundationApi::class, ExperimentalMaterial3Api::class)
@Composable
fun ChatList(a: ComponentActivity, model: ChatModel, settings: () -> Unit, open: (ChatThread) -> Unit, compose: () -> Unit) {
    var search by rememberSaveable { mutableStateOf("") }
    var unreadOnly by rememberSaveable { mutableStateOf(Demo.scene == "chats-unread") }
    var picked by remember { mutableStateOf(if (Demo.scene == "chats-select") model.threads.take(2).map { it.id }.toSet() else emptySet()) }
    var menu by remember { mutableStateOf<ChatThread?>(null) }
    var askHide by remember { mutableStateOf<Set<Long>?>(null) }
    val selecting = picked.isNotEmpty()
    LaunchedEffect(model.loaded) { if (Demo.scene == "chats-select" && picked.isEmpty()) picked = model.threads.take(2).map { it.id }.toSet() }
    BackHandler(selecting) { picked = emptySet() }
    val perms = rememberLauncherForActivityResult(RequestMultiplePermissions()) { model.changed() }
    val shown = model.threads.filter { (!unreadOnly || it.unread > 0) && (it.title + " " + it.snippet).contains(search.trim(), ignoreCase = true) }

    Scaffold(
        topBar = {
            if (selecting) Row(Modifier.fillMaxWidth().statusBarsPadding().padding(horizontal = 8.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                IconButton({ picked = emptySet() }) { Icon(Ico["x"], "Cancel") }
                Text("${picked.size} selected", style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
                TextButton({ picked = if (picked.size == shown.size) emptySet() else shown.map { it.id }.toSet() }) { Text(if (picked.size == shown.size) "Select none" else "Select all") }
                IconButton({ ChatData.markRead(a, picked, model.threads); picked = emptySet(); model.changed() }) { Icon(Ico["check"], "Mark read") }
                IconButton({ askHide = picked }) { Icon(Ico["trash"], "Hide from Tether Link") }
            } else Column(Modifier.statusBarsPadding()) { TabTop("Chats", settings) }
        },
        floatingActionButton = { if (!selecting && model.allowed) ExtendedFloatingActionButton(text = { Text("New chat") }, icon = { Icon(Ico["edit"], null) }, onClick = compose, modifier = Modifier.semantics { contentDescription = "New chat" }) },
        contentWindowInsets = WindowInsets(0),
    ) { pad ->
        Column(Modifier.padding(pad).fillMaxSize()) {
            if (!model.allowed) return@Column Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("Your texts appear here once Tether Link may read them. They stay on this phone.")
                Button({ perms.launch(TEXTS) }) { Text("Allow texts and contacts") }
            }
            OutlinedTextField(search, { search = it }, Modifier.fillMaxWidth().padding(horizontal = 16.dp), placeholder = { Text("Search chats") },
                leadingIcon = { Icon(Ico["search"], null) }, singleLine = true, shape = RoundedCornerShape(28.dp),
                trailingIcon = { if (search.isNotEmpty()) IconButton({ search = "" }) { Icon(Ico["x"], "Clear search") } })
            Row(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilterChip(!unreadOnly, { unreadOnly = false }, { Text("All") })
                FilterChip(unreadOnly, { unreadOnly = true }, { Text("Unread") })
            }
            if (model.loaded && shown.isEmpty()) Text(if (search.isNotBlank() || unreadOnly) "No matching chats." else "No texts on this phone yet.",
                Modifier.padding(20.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 88.dp)) {
                items(shown, key = { it.id }) { t ->
                    val on = t.id in picked
                    Row(Modifier.fillMaxWidth()
                        .combinedClickable(onClick = { if (selecting) picked = if (on) picked - t.id else picked + t.id else open(t) },
                            onLongClick = { if (selecting) picked = picked + t.id else menu = t }, onLongClickLabel = "More for this chat")
                        .background(if (on) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.background)
                        .padding(horizontal = 16.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        if (on) Box(Modifier.size(48.dp).clip(CircleShape).background(MaterialTheme.colorScheme.primary), Alignment.Center) {
                            Icon(Ico["check"], null, tint = MaterialTheme.colorScheme.onPrimary)
                        } else Avatar(t.title, if (t.group) "" else t.addresses.firstOrNull() ?: "", t.group, 48.dp)
                        Column(Modifier.weight(1f)) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Text(t.title, Modifier.weight(1f), fontWeight = if (t.unread > 0) FontWeight.Bold else FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                Text(whenLabel(a, t.date), style = MaterialTheme.typography.bodySmall,
                                    color = if (t.unread > 0) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Text(t.snippet, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis,
                                    color = if (t.unread > 0) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant)
                                if (t.unread > 0) Badge(Modifier.padding(start = 8.dp)) { Text("${t.unread}") }
                            }
                        }
                    }
                }
            }
        }
    }
    menu?.let { t ->
        ModalBottomSheet({ menu = null }) {
            Text(t.title, Modifier.padding(horizontal = 24.dp, vertical = 8.dp), style = MaterialTheme.typography.titleMedium)
            SheetItem("chat", "Open") { menu = null; open(t) }
            if (t.unread > 0) SheetItem("check", "Mark as read") { menu = null; ChatData.markRead(a, listOf(t.id), model.threads); model.changed() }
            else SheetItem("bell", "Mark as unread") { menu = null; ChatData.markUnread(a, t.id); model.changed() }
            SheetItem("check", "Select") { menu = null; picked = setOf(t.id) }
            SheetItem("trash", "Hide from Tether Link…") { menu = null; askHide = setOf(t.id) }
            Spacer(Modifier.navigationBarsPadding().height(16.dp))
        }
    }
    askHide?.let { ids ->
        HideDialog(ids.size, { askHide = null }) { ChatData.hide(a, ids, model.threads); askHide = null; picked = emptySet(); model.changed() }
    }
}

@Composable
private fun HideDialog(n: Int, cancel: () -> Unit, ok: () -> Unit) = AlertDialog(cancel,
    title = { Text(if (n == 1) "Hide this chat?" else "Hide $n chats?") },
    text = { Text("${if (n == 1) "It is" else "They are"} hidden in Tether Link only. ${if (n == 1) "It stays" else "They stay"} in Google Messages, and a new message brings ${if (n == 1) "it" else "a chat"} back, showing only what came after. Android lets only the phone's texting app delete messages.") },
    confirmButton = { TextButton(ok) { Text("Hide") } }, dismissButton = { TextButton(cancel) { Text("Cancel") } })

@Composable
fun SheetItem(icon: String, label: String, onClick: () -> Unit) =
    Row(Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 24.dp, vertical = 14.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
        Icon(Ico[icon], null); Text(label, style = MaterialTheme.typography.bodyLarge)
    }

/** One chat: its messages and a box to answer. [t] null with [to] set is a new chat. */
@OptIn(ExperimentalFoundationApi::class, ExperimentalMaterial3Api::class)
@Composable
fun ChatScreen(a: ComponentActivity, model: ChatModel, t: ChatThread, back: () -> Unit, call: (String) -> Unit, textTo: (String) -> Unit) {
    var limit by remember(t.id) { mutableIntStateOf(100) }
    var msgs by remember(t.id) { mutableStateOf<List<ChatMsg>>(emptyList()) }
    var end by remember(t.id) { mutableStateOf(true) }
    var draft by rememberSaveable(t.id) { mutableStateOf("") }
    var chosen by remember(t.id) { mutableStateOf<String?>(null) }
    var menu by remember { mutableStateOf(false) }
    var askHide by remember { mutableStateOf(false) }
    var msgMenu by remember { mutableStateOf<ChatMsg?>(null) }
    var viewing by remember { mutableStateOf<ChatPart?>(null) }
    val scope = rememberCoroutineScope()
    BackHandler(onBack = back)
    LaunchedEffect(t.id) { if (t.unread > 0) { ChatData.markRead(a, listOf(t.id), model.threads); model.changed() } }
    LaunchedEffect(t.id, limit, model.version) {
        val (m, e) = withContext(Dispatchers.IO) { runCatching { ChatData.messages(a, t.id, limit) }.getOrDefault(msgs to end) }
        msgs = m; end = e
        // A reply handed to Google Messages is done once it shows up in the chat.
        model.pending.removeAll { p -> p.thread == t.id && p.state == "handed" && m.any { it.out && it.body == p.text && it.date >= p.at - 60_000 } }
    }
    val (route, live) = ChatData.route(t.id)
    val modes = Ui.sendModes(t.group, t.sms, route, live)
    val mode = modes.firstOrNull { it.mode == chosen } ?: modes.firstOrNull()
    val places = Ui.layout(msgs.map { it.date }, msgs.map { it.out }, msgs.map { it.sender }, ::dayOf)
    val mine = model.pending.filter { it.thread == t.id }
    val list = rememberLazyListState()
    LaunchedEffect(msgs.size, mine.size) { list.animateScrollToItem(0) }

    Scaffold(
        topBar = {
            Row(Modifier.fillMaxWidth().statusBarsPadding().padding(horizontal = 4.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                IconButton(back) { Icon(Ico["left"], "Back") }
                Avatar(t.title, if (t.group) "" else t.addresses.firstOrNull() ?: "", t.group, 36.dp)
                Column(Modifier.weight(1f).padding(start = 10.dp)) {
                    Text(t.title, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (t.solo != null && t.title != Ui.formatPhone(t.solo)) Text(Ui.formatPhone(t.solo), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    else if (t.group && t.members.isNotEmpty()) Text("${t.members.size} people", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                t.solo?.let { n -> IconButton({ call(n) }) { Icon(Ico["phone"], "Call") } }
                Box {
                    IconButton({ menu = true }) { Icon(Ico["dots"], "More") }
                    DropdownMenu(menu, { menu = false }) {
                        DropdownMenuItem({ Text("Open in Google Messages") }, { menu = false; openInMessages(a, t.id) }, leadingIcon = { Icon(Ico["open"], null) })
                        DropdownMenuItem({ Text("Mark as unread") }, { menu = false; ChatData.markUnread(a, t.id); model.changed(); back() }, leadingIcon = { Icon(Ico["bell"], null) })
                        DropdownMenuItem({ Text("Hide from Tether Link…") }, { menu = false; askHide = true }, leadingIcon = { Icon(Ico["trash"], null) })
                    }
                }
            }
        },
        bottomBar = {
            Column(Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainer).navigationBarsPadding().imePadding().padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                if (modes.size > 1) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    modes.forEach { m -> FilterChip(mode == m, { chosen = m.mode }, { Text(m.label) }) }
                }
                if (mode == null) {
                    Text("This RCS chat can only be answered in Google Messages, and its phone notification is gone (read or dismissed).",
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        FilledTonalButton({ openInMessages(a, t.id) }) { Text("Open in Google Messages") }
                        // A separate SMS chat with the one person known, not this RCS chat.
                        if (t.members.size == 1) OutlinedButton({ textTo(t.members[0]) }) { Text("Text ${ChatData.nameOf(a, t.members[0]) ?: Ui.formatPhone(t.members[0])} by SMS") }
                    }
                } else {
                    Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(draft, { draft = it }, Modifier.weight(1f), placeholder = { Text("Message") }, maxLines = 6, shape = RoundedCornerShape(24.dp))
                        FilledIconButton({ model.send(t.id, t.addresses, draft.trim(), mode.mode); draft = "" }, Modifier.size(52.dp), enabled = draft.isNotBlank()) {
                            Icon(Ico["send"], mode.label)
                        }
                    }
                    Text(mode.label + if (mode.note.isNotEmpty()) " · ${mode.note}" else "", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        },
        contentWindowInsets = WindowInsets(0),
    ) { pad ->
        // Newest at the bottom: the list is drawn from the bottom up.
        LazyColumn(Modifier.padding(pad).fillMaxSize(), state = list, reverseLayout = true, contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp)) {
            items(mine.reversed(), key = { "p" + it.cid }) { p -> PendingBubble(p, { draft = p.text; model.pending.remove(p) }) { model.pending.remove(p) } }
            items(msgs.indices.reversed().toList(), key = { msgs[it].key }) { i ->
                val m = msgs[i]; val pl = places[i]
                Column {
                    if (pl.day) Box(Modifier.fillMaxWidth().padding(top = 14.dp, bottom = 6.dp), Alignment.Center) {
                        Text(dayLabel(a, m.date), Modifier.clip(RoundedCornerShape(99.dp)).background(MaterialTheme.colorScheme.surfaceVariant).padding(horizontal = 12.dp, vertical = 3.dp),
                            style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    Bubble(a, m, t.group, pl.first, { msgMenu = m }) { viewing = it }
                }
            }
            if (!end && msgs.isNotEmpty()) item { Box(Modifier.fillMaxWidth().padding(8.dp), Alignment.Center) { OutlinedButton({ limit += 100 }) { Text("Load older messages") } } }
        }
    }
    msgMenu?.let { m ->
        ModalBottomSheet({ msgMenu = null }) {
            if (m.body.isNotEmpty()) SheetItem("clip", "Copy text") {
                msgMenu = null
                a.getSystemService(android.content.ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Message", m.body))
            }
            m.parts.forEach { p -> SheetItem("clip", "Save ${p.name} to Downloads") {
                msgMenu = null
                scope.launch { val n = withContext(Dispatchers.IO) { ChatData.save(a, p) }; Toast.makeText(a, if (n != null) "Saved to Downloads" else "Could not save it", Toast.LENGTH_SHORT).show() }
            } }
            SheetItem("trash", "Hide from Tether Link") { msgMenu = null; ChatData.hideMessage(a, m.key); model.changed() }
            Spacer(Modifier.navigationBarsPadding().height(16.dp))
        }
    }
    if (askHide) HideDialog(1, { askHide = false }) { askHide = false; ChatData.hide(a, listOf(t.id), model.threads); model.changed(); back() }
    viewing?.let { p -> PictureViewer(a, p) { viewing = null } }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Bubble(a: ComponentActivity, m: ChatMsg, group: Boolean, first: Boolean, more: () -> Unit, view: (ChatPart) -> Unit) {
    val cs = MaterialTheme.colorScheme
    val fg = if (m.out) cs.onPrimary else cs.onSurface
    Row(Modifier.fillMaxWidth().padding(top = if (first) 8.dp else 2.dp), horizontalArrangement = if (m.out) Arrangement.End else Arrangement.Start, verticalAlignment = Alignment.Top) {
        if (group && !m.out) Box(Modifier.width(40.dp)) { if (first) Avatar(m.sender, "", false, 32.dp) }
        Column(Modifier.widthIn(max = 300.dp).clip(RoundedCornerShape(18.dp)).background(if (m.out) cs.primary else cs.surfaceVariant)
            .combinedClickable(onClick = {}, onLongClick = more, onLongClickLabel = "More for this message").padding(horizontal = 12.dp, vertical = 8.dp)) {
            if (group && !m.out && first) Text(m.sender, style = MaterialTheme.typography.labelLarge, color = cs.primary)
            m.parts.forEach { p ->
                if (p.image) Picture(a, p, Modifier.padding(vertical = 4.dp).clip(RoundedCornerShape(12.dp)).clickable { view(p) })
                else Text("📎 ${p.name}", Modifier.clickable(onClick = more).padding(vertical = 4.dp), color = fg, textDecoration = TextDecoration.Underline)
            }
            if (m.body.isNotEmpty()) Text(linked(m.body, fg), color = fg, style = MaterialTheme.typography.bodyLarge)
            Text(listOfNotNull(android.text.format.DateFormat.getTimeFormat(a).format(m.date), if (m.rcs) "RCS" else m.kind.uppercase(), m.status.ifEmpty { null }).joinToString(" · "),
                style = MaterialTheme.typography.labelSmall, color = fg.copy(alpha = .75f))
        }
    }
}

@Composable
private fun linked(text: String, color: androidx.compose.ui.graphics.Color) = buildAnnotatedString {
    for (s in Ui.linkify(text)) {
        val url = s.url
        if (url == null) append(s.text)
        else withLink(LinkAnnotation.Url(url, TextLinkStyles(SpanStyle(color = color, textDecoration = TextDecoration.Underline)))) { append(s.text) }
    }
}

@Composable
private fun PendingBubble(p: Pending, edit: () -> Unit, remove: () -> Unit) {
    val cs = MaterialTheme.colorScheme
    // Sending: like a sent message, paler. Handed: waiting, not wrong. Failed or unknown: the error colours.
    val (bg, fg) = when (p.state) {
        "pending" -> cs.primary.copy(alpha = .6f) to cs.onPrimary
        "handed" -> cs.secondaryContainer to cs.onSecondaryContainer
        else -> cs.errorContainer to cs.onErrorContainer
    }
    Row(Modifier.fillMaxWidth().padding(top = 8.dp), horizontalArrangement = Arrangement.End) {
        Column(Modifier.widthIn(max = 300.dp).clip(RoundedCornerShape(18.dp)).background(bg).padding(horizontal = 12.dp, vertical = 8.dp)) {
            Text(p.text, color = fg)
            Text(when (p.state) {
                "pending" -> "Sending…"
                "failed" -> "Not sent: ${p.error}"
                "handed" -> "Handed to Google Messages. It shows here once it is in the chat."
                else -> "May or may not have been sent. ${p.error}"
            }, style = MaterialTheme.typography.labelSmall, color = fg)
            if (p.state != "pending") Row {
                if (p.state != "handed") TextButton(edit) { Text("Edit") }
                TextButton(remove) { Text("Remove") }
            }
        }
    }
}

@Composable
private fun Picture(a: ComponentActivity, p: ChatPart, mod: Modifier, px: Int = 720) {
    val bmp by produceState<Bitmap?>(null, p.id) { value = withContext(Dispatchers.IO) { ChatData.picture(a, p, px) } }
    val b = bmp
    if (b == null) Box(mod.size(220.dp, 160.dp).background(MaterialTheme.colorScheme.surface), Alignment.Center) { Text("Loading picture…", style = MaterialTheme.typography.bodySmall) }
    else Image(b.asImageBitmap(), p.name, mod.widthIn(max = 260.dp).heightIn(max = 320.dp), contentScale = ContentScale.Fit)
}

@Composable
private fun PictureViewer(a: ComponentActivity, p: ChatPart, close: () -> Unit) {
    BackHandler(onBack = close)
    androidx.compose.ui.window.Dialog(close, androidx.compose.ui.window.DialogProperties(usePlatformDefaultWidth = false)) {
        Box(Modifier.fillMaxSize().background(androidx.compose.ui.graphics.Color.Black).clickable(onClick = close), Alignment.Center) {
            Picture(a, p, Modifier.fillMaxWidth(), 2048)
            IconButton(close, Modifier.align(Alignment.TopEnd).statusBarsPadding()) { Icon(Ico["x"], "Close", tint = androidx.compose.ui.graphics.Color.White) }
        }
    }
}

/** A new chat: recipients from the phone's contacts or typed numbers, then the first message. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun NewChat(a: ComponentActivity, model: ChatModel, start: List<Ui.Person>, back: () -> Unit, opened: (Long) -> Unit) {
    BackHandler(onBack = back)
    var to by remember { mutableStateOf(if (Demo.scene == "chat-new") DemoChats.people().take(1) else start) }
    var typed by remember { mutableStateOf(if (Demo.scene == "chat-new") "sa" else "") }
    var draft by rememberSaveable { mutableStateOf("") }
    val people by produceState(emptyList<Ui.Person>()) { value = withContext(Dispatchers.IO) { ChatData.people(a) } }
    val offers = Ui.suggest(people, typed, to)
    var sending by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    fun chatWith(list: List<ChatThread>) = if (to.size == 1) list.firstOrNull { !it.group && it.addresses.size == 1 && Ui.numberKey(it.addresses[0]) == Ui.numberKey(to[0].number) }
        else list.firstOrNull { t -> t.addresses.size == to.size && t.addresses.map(Ui::numberKey).toSet() == to.map { Ui.numberKey(it.number) }.toSet() }
    fun send() {
        val text = draft.trim()
        if (text.isEmpty() || to.isEmpty() || sending) return
        // One person, or the same group, you already have a chat with: continue that chat.
        val same = chatWith(model.threads)
        draft = ""
        if (same != null) { model.send(same.id, same.addresses, text, "sms"); opened(same.id); return }
        sending = true
        // A new chat exists once the phone has stored the message: open it then.
        model.send(0, to.map { it.number }, text, "sms") {
            scope.launch {
                repeat(10) { model.reload(); chatWith(model.threads)?.let { t -> opened(t.id); return@launch }; delay(500) }
                sending = false; back()
            }
        }
    }
    Scaffold(
        topBar = {
            Row(Modifier.fillMaxWidth().statusBarsPadding().padding(horizontal = 4.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                IconButton(back) { Icon(Ico["left"], "Back") }
                Text("New chat", style = MaterialTheme.typography.titleLarge)
            }
        },
        bottomBar = {
            Column(Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainer).navigationBarsPadding().imePadding().padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(draft, { draft = it }, Modifier.weight(1f), placeholder = { Text("Message") }, maxLines = 6, shape = RoundedCornerShape(24.dp))
                    FilledIconButton(::send, Modifier.size(52.dp), enabled = draft.isNotBlank() && to.isNotEmpty()) { Icon(Ico["send"], "Send") }
                }
                if (sending) LinearProgressIndicator(Modifier.fillMaxWidth())
                Text(if (sending) "Sending…" else if (to.size > 1) "Send as group MMS · Everyone sees all replies. Carrier rates may apply." else "Send as SMS · Carrier rates may apply.",
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        },
        contentWindowInsets = WindowInsets(0),
    ) { pad ->
        Column(Modifier.padding(pad).padding(horizontal = 16.dp)) {
            if (to.isNotEmpty()) FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                to.forEach { p -> InputChip(true, { to = to - p }, { Text(p.name.ifEmpty { Ui.formatPhone(p.number) }) },
                    trailingIcon = { Icon(Ico["x"], "Remove ${p.name.ifEmpty { p.number }}", Modifier.size(18.dp)) }) }
            }
            OutlinedTextField(typed, { typed = it }, Modifier.fillMaxWidth(), label = { Text("To: name or number") }, singleLine = true)
            LazyColumn {
                items(offers, key = { it.number + it.name }) { p ->
                    Row(Modifier.fillMaxWidth().clickable { to = to + p; typed = "" }.padding(vertical = 10.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                        Avatar(p.name, p.number, false, 40.dp)
                        Column {
                            Text(p.name.ifEmpty { Ui.formatPhone(p.number) })
                            Text(if (p.name.isEmpty()) "New number" else "${Ui.formatPhone(p.number)} · ${p.label}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                }
            }
        }
    }
}

/** Google Messages (or the phone's texting app) at this chat. */
fun openInMessages(a: ComponentActivity, thread: Long) {
    val app = android.provider.Telephony.Sms.getDefaultSmsPackage(a)
    val view = Intent(Intent.ACTION_VIEW, Uri.parse("content://mms-sms/conversations/$thread")).apply { if (app != null) setPackage(app) }
    runCatching { a.startActivity(view) }.onFailure { Toast.makeText(a, "The phone's texting app did not open", Toast.LENGTH_SHORT).show() }
}

/** Places an ordinary phone call through Android; the Phone app shows it. */
fun placeCall(a: ComponentActivity, number: String) {
    if (Demo.on) return
    val tel = a.getSystemService(TelephonyManager::class.java)
    if (runCatching { tel.isEmergencyNumber(number) }.getOrDefault(false)) {
        // The Phone app handles emergency numbers itself.
        a.startActivity(Intent(Intent.ACTION_DIAL, Uri.fromParts("tel", number, null))); return
    }
    val i = if (a.checkSelfPermission(Manifest.permission.CALL_PHONE) == PackageManager.PERMISSION_GRANTED) Intent.ACTION_CALL else Intent.ACTION_DIAL
    runCatching { a.startActivity(Intent(i, Uri.fromParts("tel", number, null))) }
}
