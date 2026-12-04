package link.tether.app

import android.Manifest
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.content.pm.PackageManager
import android.database.ContentObserver
import android.graphics.Bitmap
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.CallLog
import android.provider.ContactsContract
import android.text.format.DateFormat
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.selection.toggleable
import androidx.compose.ui.semantics.Role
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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonPrimitive
import link.tether.protocol.Ui
import kotlin.concurrent.thread

private val READ_PEOPLE = arrayOf(Manifest.permission.READ_CONTACTS)
private val EDIT_PEOPLE = arrayOf(Manifest.permission.READ_CONTACTS, Manifest.permission.WRITE_CONTACTS)
private val CALL_LOG = arrayOf(Manifest.permission.READ_CALL_LOG, Manifest.permission.CALL_PHONE, Manifest.permission.READ_CONTACTS)
private val PHONE_TYPES = listOf("mobile" to "Mobile", "home" to "Home", "work" to "Work", "main" to "Main", "other" to "Other", "custom" to "Custom")
private val EMAIL_TYPES = listOf("home" to "Home", "work" to "Work", "other" to "Other", "custom" to "Custom")
private val ARROW = mapOf("incoming" to "in", "outgoing" to "out", "missed" to "missed", "declined" to "x", "blocked" to "block")
private fun typeLabel(v: CVal, types: List<Pair<String, String>>) = if (v.type == "custom") v.label.ifEmpty { "Other" } else types.firstOrNull { it.first == v.type }?.second ?: "Other"

/** The Calls and Contacts tabs' state: the phone's contacts and call log, reloaded when they change. */
class PeopleModel(private val a: ComponentActivity) {
    var book by mutableStateOf(Book(emptyList(), emptyList(), false))
    var calls by mutableStateOf<List<CallRow>>(emptyList())
    var loaded by mutableStateOf(false)
    var callsLoaded by mutableStateOf(false)
    var error by mutableStateOf("")
    var version by mutableIntStateOf(0)
    private fun has(p: String) = a.checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED
    val canRead get() = Demo.on || has(Manifest.permission.READ_CONTACTS)
    val canCalls get() = Demo.on || has(Manifest.permission.READ_CALL_LOG)
    val canEdit get() = Demo.on || (has(Manifest.permission.WRITE_CONTACTS) && book.canEdit)

    suspend fun reload() {
        if (canRead) withContext(Dispatchers.IO) { runCatching { PeopleData.book(a) } }
            .onSuccess { book = it; error = "" }.onFailure { error = "Could not read the phone's contacts: ${it.message}" }
        loaded = true
        if (canCalls) calls = withContext(Dispatchers.IO) { runCatching { PeopleData.calls(a) }.getOrDefault(calls) }
        callsLoaded = true
    }
    fun changed() { version++ }
    fun byId(id: Long) = book.list.firstOrNull { it.id == id }
    fun byNumber(n: String): Contact? {
        val k = Ui.numberKey(n).ifEmpty { return null }
        return book.list.firstOrNull { c -> c.phones.any { Ui.numberKey(it.value) == k } }
    }

    /** Runs a change off the main thread; says what happened, then reloads. */
    fun change(done: String?, work: () -> Unit, after: () -> Unit = {}) = thread {
        val err = runCatching(work).exceptionOrNull()
        a.runOnUiThread {
            val msg = if (err != null) err.message ?: "That did not work." else done
            if (msg != null) Toast.makeText(a, msg, Toast.LENGTH_SHORT).show()
            if (err == null) after()
            changed()
        }
    }
}

/** Reloads when the phone's contacts or call log change, from Tether Link or any other app. */
@Composable
fun WatchPeople(m: PeopleModel) {
    val c = LocalContext.current
    DisposableEffect(m.canRead, m.canCalls) {
        if (Demo.on) return@DisposableEffect onDispose {}
        val h = Handler(Looper.getMainLooper())
        val bump = Runnable { m.changed() }
        val o = object : ContentObserver(h) { override fun onChange(self: Boolean) { h.removeCallbacks(bump); h.postDelayed(bump, 500) } }
        if (m.canRead) c.contentResolver.registerContentObserver(ContactsContract.Contacts.CONTENT_URI, true, o)
        if (m.canCalls) c.contentResolver.registerContentObserver(CallLog.Calls.CONTENT_URI, true, o)
        onDispose { c.contentResolver.unregisterContentObserver(o); h.removeCallbacks(bump) }
    }
    LaunchedEffect(m.version, m.canRead, m.canCalls) { m.reload() }
}

/** A Tether Link video contact with this name, if there is one. */
fun videoContact(name: String): JsonObject? =
    if (name.isBlank()) null else Video.contacts.firstOrNull { it["name"]?.jsonPrimitive?.contentOrNull.equals(name.trim(), true) }

/** Starts a Tether Link video or audio call, asking for the camera and microphone first. */
@Composable
fun rememberVideoCall(a: ComponentActivity): (JsonObject, String) -> Unit {
    var pending by remember { mutableStateOf<Pair<JsonObject, String>?>(null) }
    fun place(c: JsonObject, kind: String) {
        if (Demo.on) return
        Video.start(a)
        Video.startCall(c["fp"]!!.jsonPrimitive.content, c["name"]?.jsonPrimitive?.contentOrNull ?: "", kind) { err -> a.runOnUiThread { if (err != null) Toast.makeText(a, err, Toast.LENGTH_LONG).show() } }
        a.startActivity(Intent(a, VideoCallActivity::class.java))
    }
    val perms = rememberLauncherForActivityResult(RequestMultiplePermissions()) { r ->
        val (c, kind) = pending ?: return@rememberLauncherForActivityResult
        pending = null
        if (r[Manifest.permission.RECORD_AUDIO] == true) place(c, kind) else Toast.makeText(a, "A call needs the microphone. You can allow it in App info.", Toast.LENGTH_LONG).show()
    }
    return { c, kind ->
        if (callPermissions(kind).all { a.checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED }) place(c, kind)
        else { pending = c to kind; perms.launch(callPermissions(kind)) }
    }
}

@Composable
private fun Header(text: String) = Text(text, Modifier.padding(start = 20.dp, top = 14.dp, bottom = 4.dp), style = MaterialTheme.typography.labelLarge,
    color = MaterialTheme.colorScheme.onSurfaceVariant, fontWeight = FontWeight.SemiBold)

@Composable
private fun Ask(text: String, button: String, perms: Array<String>, after: () -> Unit) {
    val l = rememberLauncherForActivityResult(RequestMultiplePermissions()) { after() }
    Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(text)
        Button({ l.launch(perms) }) { Text(button) }
    }
}

@Composable
private fun Search(value: String, set: (String) -> Unit, hint: String) =
    OutlinedTextField(value, set, Modifier.fillMaxWidth().padding(horizontal = 16.dp), placeholder = { Text(hint) }, singleLine = true,
        leadingIcon = { Icon(Ico["search"], null) }, trailingIcon = { if (value.isNotEmpty()) IconButton({ set("") }) { Icon(Ico["x"], "Clear search") } },
        shape = RoundedCornerShape28)

private val RoundedCornerShape28 = androidx.compose.foundation.shape.RoundedCornerShape(28.dp)

// ---------------------------------------------------------------------------------------------
// Calls

/** A row of the Calls tab: a call from the log, or a number from the contacts. */
private data class CallItem(val name: String, val number: String, val label: String, val call: CallRow?)

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun CallsTab(a: ComponentActivity, m: PeopleModel, settings: () -> Unit, openContact: (Long) -> Unit, addContact: (String) -> Unit, text: (String) -> Unit) {
    var filter by rememberSaveable { mutableStateOf(if (Demo.scene == "calls-missed") "missed" else "recent") }
    var find by rememberSaveable { mutableStateOf("") }
    var dial by rememberSaveable { mutableStateOf(Demo.scene == "calls-dial") }
    var sheet by remember { mutableStateOf<CallItem?>(null) }
    val c = LocalContext.current
    val items = when (filter) {
        "contacts" -> m.book.list.flatMap { x -> x.phones.map { CallItem(x.shown, it.value, typeLabel(it, PHONE_TYPES), null) } }
        else -> m.calls.filter { filter == "recent" || it.type == "missed" }.map { CallItem(it.name, it.number, "", it) }
    }
    val q = find.trim()
    val digits = if (q.isNotEmpty() && q.all { it.isDigit() || it in " -+()." }) q.filter(Char::isDigit) else ""
    val rows = if (q.isEmpty()) items else items.filter { it.name.contains(q, true) || (digits.isNotEmpty() && it.number.filter(Char::isDigit).contains(digits)) }

    Scaffold(
        topBar = { Column(Modifier.statusBarsPadding()) { TabTop("Calls", settings) } },
        floatingActionButton = { ExtendedFloatingActionButton(text = { Text("Dial pad") }, icon = { Icon(Ico["keypad"], null) }, onClick = { dial = true },
            modifier = Modifier.semantics { contentDescription = "Dial pad" }) },
        contentWindowInsets = WindowInsets(0),
    ) { pad ->
        Column(Modifier.padding(pad).fillMaxSize()) {
            if (!m.canCalls) return@Column Ask("Your recent calls appear here once Tether Link may read the call log. It stays on this phone.",
                "Allow the call log", CALL_LOG) { m.changed() }
            Search(find, { find = it }, "Search name or number")
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf("recent" to "Recent", "missed" to "Missed", "contacts" to "Contacts").forEach { (k, t) -> FilterChip(filter == k, { filter = k }, { Text(t, maxLines = 1, softWrap = false) }) }
            }
            if (rows.isEmpty()) Text(when {
                !m.callsLoaded -> "Loading…"
                q.isNotEmpty() -> "No matches."
                filter == "contacts" -> if (!m.canRead) "Allow contacts to list them here." else "No contacts with a phone number."
                filter == "missed" -> "No missed calls."
                else -> "No recent calls."
            }, Modifier.padding(20.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 88.dp)) {
                rows.forEachIndexed { i, r ->
                    val head = if (r.call != null) dayLabel(c, r.call.date).takeIf { i == 0 || dayLabel(c, rows[i - 1].call!!.date) != it }
                        else Ui.letter(r.name).takeIf { i == 0 || Ui.letter(rows[i - 1].name) != it }
                    if (head != null) item(key = "h$i") { Header(head) }
                    item(key = "r$i") { CallLine(r) { sheet = r } }
                }
            }
        }
    }
    sheet?.let { r -> CallSheet(a, m, r, { sheet = null }, openContact, addContact, text) }
    if (dial) DialPad(a, m, { dial = false }, addContact)
}

@Composable
private fun CallLine(r: CallItem, open: () -> Unit) {
    val c = LocalContext.current
    val missed = r.call?.type == "missed"
    Row(Modifier.fillMaxWidth().clickable(onClick = open).padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Avatar(r.name, r.number)
        Column(Modifier.weight(1f)) {
            Text(r.name.ifEmpty { Ui.formatPhone(r.number).ifEmpty { "Private number" } }, maxLines = 1, overflow = TextOverflow.Ellipsis,
                fontWeight = FontWeight.SemiBold, color = if (missed) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface)
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                val tint = if (missed) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant
                if (r.call != null) {
                    Icon(Ico[ARROW[r.call.type] ?: "phone"], null, Modifier.size(14.dp), tint = tint)
                    Text(Ui.callKind(r.call.type, r.call.duration), style = MaterialTheme.typography.bodySmall, color = tint)
                } else Text("${r.label} · ${Ui.formatPhone(r.number)}", style = MaterialTheme.typography.bodySmall, color = tint, maxLines = 1)
            }
        }
        if (r.call != null) Text(DateFormat.getTimeFormat(c).format(r.call.date), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun CallSheet(a: ComponentActivity, m: PeopleModel, r: CallItem, close: () -> Unit, openContact: (Long) -> Unit, addContact: (String) -> Unit, text: (String) -> Unit) {
    val contact = m.byNumber(r.number)
    val name = contact?.shown ?: r.name
    val vc = videoContact(name)
    val video = rememberVideoCall(a)
    val ok = Ui.dialable(r.number) != null
    val c = LocalContext.current
    ModalBottomSheet(close) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp).padding(bottom = 24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Avatar(name, r.number, size = 72.dp)
            Text(name.ifEmpty { Ui.formatPhone(r.number).ifEmpty { "Private number" } }, style = MaterialTheme.typography.titleLarge)
            if (name.isNotEmpty() && r.number.isNotEmpty()) Text(Ui.formatPhone(r.number), color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (r.call != null) Text("${Ui.callKind(r.call.type, r.call.duration)} · ${dayLabel(c, r.call.date)} ${DateFormat.getTimeFormat(c).format(r.call.date)}",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Spacer(Modifier.height(8.dp))
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Button({ close(); placeCall(a, r.number) }, enabled = ok) { Icon(Ico["phone"], null, Modifier.size(18.dp)); Spacer(Modifier.width(6.dp)); Text("Call") }
                FilledTonalButton({ close(); text(r.number) }, enabled = ok) { Icon(Ico["chat"], null, Modifier.size(18.dp)); Spacer(Modifier.width(6.dp)); Text("Message") }
                if (vc != null) FilledTonalButton({ close(); video(vc, "video") }, enabled = Video.call.value == null) { Icon(Ico["video"], null, Modifier.size(18.dp)); Spacer(Modifier.width(6.dp)); Text("Video") }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (contact != null) TextButton({ close(); openContact(contact.id) }) { Text("Open contact") }
                else if (ok) TextButton({ close(); addContact(r.number) }) { Text("Add to contacts") }
                if (r.number.isNotEmpty()) TextButton({
                    c.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Number", r.number)); close()
                }) { Text("Copy number") }
            }
            if (vc != null) Text("Video calls go to ${vc["name"]!!.jsonPrimitive.content}'s Tether Link, not to the phone number.",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

private val KEYS = listOf("1" to "", "2" to "ABC", "3" to "DEF", "4" to "GHI", "5" to "JKL", "6" to "MNO", "7" to "PQRS", "8" to "TUV", "9" to "WXYZ", "*" to "", "0" to "+", "#" to "")

@OptIn(ExperimentalMaterial3Api::class, ExperimentalFoundationApi::class)
@Composable
private fun DialPad(a: ComponentActivity, m: PeopleModel, close: () -> Unit, addContact: (String) -> Unit) {
    var number by rememberSaveable { mutableStateOf(if (Demo.scene == "calls-dial") "8015550142" else "") }
    val match = if ((Ui.dialable(number)?.length ?: 0) >= 7) m.byNumber(number) else null
    val ok = Ui.dialable(number) != null
    ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 24.dp).padding(bottom = 24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text(Ui.formatPhone(number).ifEmpty { number }.ifEmpty { " " }, fontSize = 32.sp, maxLines = 1, overflow = TextOverflow.StartEllipsis,
                modifier = Modifier.semantics { contentDescription = "Number: $number" })
            Text(match?.shown ?: " ", color = MaterialTheme.colorScheme.primary)
            KEYS.chunked(3).forEach { row ->
                Row(horizontalArrangement = Arrangement.spacedBy(20.dp)) {
                    row.forEach { (d, l) ->
                        Surface(shape = CircleShape, color = MaterialTheme.colorScheme.surfaceContainerHigh, modifier = Modifier.size(72.dp).clip(CircleShape)
                            .combinedClickable(onLongClick = { if (d == "0") number += "+" }, onClick = { number = (number + d).take(40) })
                            .semantics { contentDescription = d }) {
                            Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
                                // The keys are a fixed size, so their digits do not grow with the text size.
                                val k = androidx.compose.ui.platform.LocalDensity.current.fontScale
                                Text(d, fontSize = (26 / k).sp, lineHeight = (30 / k).sp)
                                if (l.isNotEmpty()) Text(l, fontSize = (10 / k).sp, lineHeight = (12 / k).sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                    }
                }
            }
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f), Alignment.Center) {
                    if (ok && match == null) TextButton({ close(); addContact(number) }) { Text("Add contact") }
                }
                FilledIconButton({ close(); placeCall(a, number) }, Modifier.size(64.dp), enabled = ok) { Icon(Ico["phone"], "Call", Modifier.size(28.dp)) }
                Box(Modifier.weight(1f), Alignment.Center) {
                    if (number.isNotEmpty()) Box(Modifier.size(48.dp).clip(CircleShape).combinedClickable(onLongClick = { number = "" }, onClick = { number = number.dropLast(1) })
                        .semantics { contentDescription = "Delete a digit" }, Alignment.Center) { Icon(Ico["left"], null) }
                }
            }
            Text("Calls go out through this phone's Phone app.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Contacts

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ContactsTab(m: PeopleModel, settings: () -> Unit, open: (Long) -> Unit, create: () -> Unit, duplicates: () -> Unit) {
    var find by rememberSaveable { mutableStateOf("") }
    var place by rememberSaveable { mutableStateOf("all") }
    var more by remember { mutableStateOf(false) }
    val list = m.book.list
    val counts = mapOf("all" to list.size, "google" to list.count { "google" in it.places }, "phone" to list.count { "phone" in it.places },
        "other" to list.count { it.places.isNotEmpty() && it.places.all { p -> p == "other" } })
    val inPlace = if (place == "all") list else list.filter { if (place == "other") it.places.isNotEmpty() && it.places.all { p -> p == "other" } else place in it.places }
    val found = Ui.findContacts(inPlace, find) { it.card }
    val stars = if (find.isBlank()) found.filter { it.starred } else emptyList()
    val askEdit = rememberLauncherForActivityResult(RequestMultiplePermissions()) { m.changed() }

    Scaffold(
        topBar = { Column(Modifier.statusBarsPadding()) { TabTop("Contacts", settings) {
            Box {
                IconButton({ more = true }) { Icon(Ico["dots"], "More contact tools") }
                DropdownMenu(more, { more = false }) {
                    DropdownMenuItem({ Text("Find duplicates…") }, { more = false; duplicates() }, enabled = list.size > 1)
                }
            }
        } } },
        floatingActionButton = { if (m.canRead) ExtendedFloatingActionButton(text = { Text("New contact") }, icon = { Icon(Ico["plus"], null) },
            onClick = { if (m.canEdit) create() else askEdit.launch(EDIT_PEOPLE) }, modifier = Modifier.semantics { contentDescription = "New contact" }) },
        contentWindowInsets = WindowInsets(0),
    ) { pad ->
        Column(Modifier.padding(pad).fillMaxSize()) {
            if (!m.canRead) return@Column Ask("The phone's contacts appear here once Tether Link may read them. They stay on this phone.",
                "Allow contacts", EDIT_PEOPLE) { m.changed() }
            Search(find, { find = it }, when (list.size) { 0 -> "Search contacts"; 1 -> "Search 1 contact"; else -> "Search ${list.size} contacts" })
            if (counts.count { it.key != "all" && it.value > 0 } > 1) Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf("all" to "All", "google" to "Google", "phone" to "Phone", "other" to "Apps").forEach { (k, t) ->
                    if (k == "all" || counts[k]!! > 0) FilterChip(place == k, { place = k }, { Text("$t ${counts[k]}") })
                }
            } else Spacer(Modifier.height(8.dp))
            if (m.error.isNotEmpty()) Text(m.error, Modifier.padding(horizontal = 20.dp), color = MaterialTheme.colorScheme.error)
            else if (m.loaded && !m.canEdit) Row(Modifier.padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("To make changes, allow Edit contacts.", Modifier.weight(1f), style = MaterialTheme.typography.bodySmall, color = warn())
                TextButton({ askEdit.launch(EDIT_PEOPLE) }) { Text("Allow") }
            }
            if (found.isEmpty()) Text(if (!m.loaded) "Loading…" else if (find.isNotBlank()) "No matches." else "No contacts yet.", Modifier.padding(20.dp),
                color = MaterialTheme.colorScheme.onSurfaceVariant)
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 88.dp)) {
                if (stars.isNotEmpty()) {
                    item(key = "fav") { Header("Favorites") }
                    items(stars, key = { "s${it.id}" }) { x -> ContactLine(x) { open(x.id) } }
                }
                found.forEachIndexed { i, x ->
                    val l = Ui.letter(x.shown)
                    if (i == 0 || Ui.letter(found[i - 1].shown) != l) item(key = "h$i") { Header(l) }
                    item(key = "c${x.id}") { ContactLine(x) { open(x.id) } }
                }
            }
        }
    }
}

@Composable
private fun ContactLine(x: Contact, open: () -> Unit) =
    Row(Modifier.fillMaxWidth().clickable(onClick = open).padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Avatar(x.name, x.phones.firstOrNull()?.value ?: "")
        Column(Modifier.weight(1f)) {
            Text(x.shown, maxLines = 1, overflow = TextOverflow.Ellipsis, fontWeight = FontWeight.SemiBold)
            val sub = x.company.ifEmpty { x.phones.firstOrNull()?.value?.let(Ui::formatPhone) ?: x.emails.firstOrNull()?.value ?: "" }
            if (sub.isNotEmpty()) Text(sub, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (x.starred) Icon(Ico["star"], "Favorite", Modifier.size(16.dp), tint = MaterialTheme.colorScheme.primary)
    }

/** One contact: picture, name, numbers and e-mails, with call, message, video, edit and the rest. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ContactScreen(a: ComponentActivity, m: PeopleModel, x: Contact, back: () -> Unit, edit: (Draft) -> Unit, text: (String) -> Unit) {
    BackHandler(onBack = back)
    val c = LocalContext.current
    var more by remember { mutableStateOf(false) }
    var askDelete by remember { mutableStateOf(false) }
    var askMove by remember { mutableStateOf<Pair<Place, Boolean>?>(null) }
    val pic by produceState<Bitmap?>(null, x.id, x.photo, m.version) { value = withContext(Dispatchers.IO) { PeopleData.picture(c, x) } }
    val pick = rememberLauncherForActivityResult(PickVisualMedia()) { u -> if (u != null) m.change("Picture saved", { PeopleData.setPhoto(c, x, u) }) }
    val vc = videoContact(x.name)
    val video = rememberVideoCall(a)
    val can = m.canEdit && x.editable
    val first = x.phones.firstOrNull { Ui.dialable(it.value) != null }?.value
    val inGoogle = x.where.any { it.type == "com.google" }
    val inPhone = x.where.any { it.label == "This phone only" }
    val phonePlace = m.book.accounts.firstOrNull { it.label == "This phone only" }
    val google = m.book.accounts.filter { it.type == "com.google" }

    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton(back) { Icon(Ico["left"], "Back") }
            Spacer(Modifier.weight(1f))
            IconButton({ m.change(null, { PeopleData.star(c, x) }) }, enabled = can) {
                Icon(Ico["star"], if (x.starred) "Remove favorite" else "Favorite", tint = if (x.starred) MaterialTheme.colorScheme.primary else LocalContentColor.current)
            }
            IconButton({ edit(PeopleData.draft(x)) }, enabled = can) { Icon(Ico["edit"], "Edit") }
            Box {
                IconButton({ more = true }) { Icon(Ico["dots"], "More") }
                DropdownMenu(more, { more = false }) {
                    DropdownMenuItem({ Text(if (x.photo) "Change picture" else "Add picture") }, { more = false; pick.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly)) }, enabled = can)
                    if (x.photo) DropdownMenuItem({ Text("Remove picture") }, { more = false; m.change("Picture removed", { PeopleData.setPhoto(c, x, null) }) }, enabled = can)
                    if (first != null) DropdownMenuItem({ Text("Copy number") }, { more = false
                        c.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Number", first)) })
                    DropdownMenuItem({ Text("Delete contact", color = MaterialTheme.colorScheme.error) }, { more = false; askDelete = true }, enabled = can)
                }
            }
        }
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 20.dp), horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(8.dp)) {
            val p = pic
            if (p != null) Image(p.asImageBitmap(), "Picture of ${x.shown}", Modifier.size(128.dp).clip(CircleShape), contentScale = ContentScale.Crop)
            else Avatar(x.name, x.phones.firstOrNull()?.value ?: "", size = 128.dp)
            Text(x.shown, style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
            if (x.company.isNotEmpty()) Text(x.company, color = MaterialTheme.colorScheme.onSurfaceVariant)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Button({ placeCall(a, first!!) }, enabled = first != null) { Icon(Ico["phone"], null, Modifier.size(18.dp)); Spacer(Modifier.width(6.dp)); Text("Call") }
                FilledTonalButton({ text(first!!) }, enabled = first != null) { Icon(Ico["chat"], null, Modifier.size(18.dp)); Spacer(Modifier.width(6.dp)); Text("Message") }
                if (vc != null) FilledTonalButton({ video(vc, "video") }, enabled = Video.call.value == null) { Icon(Ico["video"], null, Modifier.size(18.dp)); Spacer(Modifier.width(6.dp)); Text("Video") }
            }
            Panel {
                x.phones.forEachIndexed { i, v ->
                    if (i > 0) HorizontalDivider()
                    Row(Modifier.fillMaxWidth().clickable(enabled = Ui.dialable(v.value) != null) { placeCall(a, v.value) }.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text(Ui.formatPhone(v.value).ifEmpty { v.value })
                            Text(typeLabel(v, PHONE_TYPES) + if (v.ro) " · from another app" else "", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        IconButton({ placeCall(a, v.value) }, enabled = Ui.dialable(v.value) != null) { Icon(Ico["phone"], "Call ${v.value}") }
                        IconButton({ text(v.value) }, enabled = Ui.dialable(v.value) != null) { Icon(Ico["chat"], "Message ${v.value}") }
                    }
                }
                x.emails.forEachIndexed { i, v ->
                    if (i > 0 || x.phones.isNotEmpty()) HorizontalDivider()
                    Column(Modifier.fillMaxWidth().clickable { runCatching { a.startActivity(Intent(Intent.ACTION_SENDTO, Uri.fromParts("mailto", v.value, null))) } }.padding(vertical = 10.dp)) {
                        Text(v.value)
                        Text(typeLabel(v, EMAIL_TYPES), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
                if (x.phones.isEmpty() && x.emails.isEmpty()) Text("No numbers or e-mail addresses.", color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Text(if (x.editable) "Saved in: ${x.where.map { it.label }.distinct().joinToString(" + ").ifEmpty { x.account }}" else "From ${x.account.ifEmpty { "another app" }}, which does not allow changes.",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (can && !Demo.on) FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally)) {
                if (inGoogle && !inPhone && phonePlace != null) {
                    OutlinedButton({ askMove = phonePlace to false }) { Text("Copy to phone") }
                    OutlinedButton({ askMove = phonePlace to true }) { Text("Move to phone") }
                }
                if (!inGoogle && google.isNotEmpty()) OutlinedButton({ askMove = google[0] to true }) { Text("Move to Google") }
            }
            if (m.loaded && !m.canEdit) Text("To make changes, allow Edit contacts in Settings.", style = MaterialTheme.typography.bodySmall, color = warn())
            Spacer(Modifier.height(16.dp))
        }
    }
    if (askDelete) {
        val sync = if (x.account.isNotEmpty() && x.account != "This phone only") " It is also removed from ${x.account} and your other devices." else ""
        AlertDialog({ askDelete = false }, title = { Text("Delete ${x.shown}?") }, text = { Text("It is deleted from this phone.$sync") },
            confirmButton = { TextButton({ askDelete = false; m.change("Deleted from your phone", { PeopleData.delete(c, x) }, back) }) { Text("Delete contact", color = MaterialTheme.colorScheme.error) } },
            dismissButton = { TextButton({ askDelete = false }) { Text("Cancel") } })
    }
    askMove?.let { (to, move) ->
        val gone = if (move && inGoogle && to.label == "This phone only") " It is deleted from Google, on every device and on the web." else if (move) " It is removed from the phone's own storage." else ""
        val sync = if (to.type == "com.google") " It syncs to Google and your other devices." else ""
        AlertDialog({ askMove = null }, title = { Text("${if (move) "Move" else "Copy"} ${x.shown} to ${to.label}${if (to.type == "com.google") " (${to.name})" else ""}?") },
            text = { Text((gone + sync).trim()) },
            confirmButton = { TextButton({ askMove = null; m.change(if (move) "Moved to ${to.label}" else "Copied to ${to.label}", { PeopleData.transfer(c, x, to, move) }) }) { Text(if (move) "Move" else "Copy") } },
            dismissButton = { TextButton({ askMove = null }) { Text("Cancel") } })
    }
}

/** The new-contact and edit form, as on the computer. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ContactForm(m: PeopleModel, start: Draft, back: () -> Unit, saved: (Long) -> Unit) {
    val c = LocalContext.current
    var d by remember { mutableStateOf(start) }
    var busy by remember { mutableStateOf(false) }
    var askDiscard by remember { mutableStateOf(false) }
    var addTo by remember { mutableStateOf(false) }
    val problem = Ui.contactProblem(d.first, d.last, d.company, d.phones.map { it.value }, d.emails.map { it.value })
    val leave = { if (d != start) askDiscard = true else back() }
    BackHandler(onBack = leave)
    fun save() {
        if (problem.isNotEmpty() || busy) return
        busy = true
        val accounts = m.book.accounts
        thread {
            val r = runCatching { PeopleData.save(c, d, accounts) }
            (c as ComponentActivity).runOnUiThread {
                busy = false
                r.onSuccess { id -> Toast.makeText(c, "Saved", Toast.LENGTH_SHORT).show(); m.changed(); saved(id) }
                    .onFailure { Toast.makeText(c, it.message ?: "Could not save.", Toast.LENGTH_LONG).show() }
            }
        }
    }
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().imePadding()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton(leave) { Icon(Ico["x"], "Cancel") }
            Text(if (d.id == 0L) "New contact" else "Edit contact", style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
            Button(::save, Modifier.padding(end = 8.dp), enabled = problem.isEmpty() && !busy && m.canEdit) { Text(if (busy) "Saving…" else "Save") }
        }
        if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 20.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            if (d.id == 0L && d.phones.firstOrNull()?.value?.isNotEmpty() == true && m.book.list.any { it.editable })
                OutlinedButton({ addTo = true }, Modifier.fillMaxWidth()) { Text("Add this number to someone you already have") }
            OutlinedTextField(d.first, { d = d.copy(first = it.take(100)) }, Modifier.fillMaxWidth(), label = { Text("First name") }, singleLine = true)
            OutlinedTextField(d.last, { d = d.copy(last = it.take(100)) }, Modifier.fillMaxWidth(), label = { Text("Last name") }, singleLine = true)
            OutlinedTextField(d.company, { d = d.copy(company = it.take(100)) }, Modifier.fillMaxWidth(), label = { Text("Company") }, singleLine = true)
            Text("Phone numbers", fontWeight = FontWeight.SemiBold)
            Values(d.phones, PHONE_TYPES, "Phone number", KeyboardType.Phone) { d = d.copy(phones = it) }
            Text("E-mail", fontWeight = FontWeight.SemiBold)
            Values(d.emails, EMAIL_TYPES, "E-mail address", KeyboardType.Email) { d = d.copy(emails = it) }
            Row(Modifier.fillMaxWidth().toggleable(d.starred, role = Role.Switch) { d = d.copy(starred = it) }.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("Favorite", Modifier.weight(1f))
                Switch(d.starred, null)
            }
            val accounts = m.book.accounts
            if (d.id == 0L && accounts.size > 1) {
                var open by remember { mutableStateOf(false) }
                fun name(p: Place) = p.label + if (p.name.isNotEmpty() && p.label != "This phone only") " (${p.name})" else ""
                ExposedDropdownMenuBox(open, { open = it }) {
                    OutlinedTextField(name(accounts[d.account.coerceIn(accounts.indices)]), {}, Modifier.fillMaxWidth().menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable),
                        readOnly = true, label = { Text("Save to") }, trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(open) })
                    ExposedDropdownMenu(open, { open = false }) {
                        accounts.forEachIndexed { i, p -> DropdownMenuItem({ Text(name(p)) }, { d = d.copy(account = i); open = false }) }
                    }
                }
            }
            if (problem.isNotEmpty()) Text(problem, color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (!m.canEdit) Text("Allow Edit contacts to save.", color = warn())
            Spacer(Modifier.height(24.dp))
        }
    }
    if (askDiscard) AlertDialog({ askDiscard = false }, title = { Text("Discard the changes you have not saved?") },
        confirmButton = { TextButton({ askDiscard = false; back() }) { Text("Discard") } }, dismissButton = { TextButton({ askDiscard = false }) { Text("Keep editing") } })
    if (addTo) PickContact(m, { addTo = false }) { x ->
        addTo = false
        val number = d.phones.first()
        d = PeopleData.draft(x).let { it.copy(phones = it.phones + number.copy(ids = emptyList())) }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Values(list: List<CVal>, types: List<Pair<String, String>>, what: String, kb: KeyboardType, set: (List<CVal>) -> Unit) {
    list.forEachIndexed { i, v ->
        fun put(n: CVal) = set(list.toMutableList().also { it[i] = n })
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                OutlinedTextField(v.value, { put(v.copy(value = it.take(100))) }, Modifier.weight(1f), placeholder = { Text(what) }, singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = kb))
                var open by remember { mutableStateOf(false) }
                Box {
                    TextButton({ open = true }) { Text(types.firstOrNull { it.first == v.type }?.second ?: "Other") }
                    DropdownMenu(open, { open = false }) { types.forEach { (k, t) -> DropdownMenuItem({ Text(t) }, { put(v.copy(type = k)); open = false }) } }
                }
                IconButton({ set(list.toMutableList().also { it.removeAt(i) }) }) { Icon(Ico["x"], "Remove ${what.lowercase()}") }
            }
            if (v.type == "custom") OutlinedTextField(v.label, { put(v.copy(label = it.take(60))) }, Modifier.fillMaxWidth(), placeholder = { Text("Label") }, singleLine = true)
        }
    }
    TextButton({ set(list + CVal("", types[0].first)) }) { Text("Add ${what.lowercase()}") }
}

@Composable
private fun PickContact(m: PeopleModel, close: () -> Unit, pick: (Contact) -> Unit) {
    var find by remember { mutableStateOf("") }
    val l = Ui.findContacts(m.book.list.filter { it.editable }, find) { it.card }.take(200)
    AlertDialog(close, title = { Text("Add to which contact?") }, confirmButton = {}, dismissButton = { TextButton(close) { Text("Cancel") } }, text = {
        Column {
            OutlinedTextField(find, { find = it }, Modifier.fillMaxWidth(), placeholder = { Text("Search") }, singleLine = true)
            LazyColumn(Modifier.heightIn(max = 360.dp)) { items(l, key = { it.id }) { x -> ContactLine(x) { pick(x) } } }
        }
    })
}

/** Contacts that look like the same person, shown as one with the phone's own merge. */
@Composable
fun DuplicatesScreen(m: PeopleModel, back: () -> Unit) {
    BackHandler(onBack = back)
    val c = LocalContext.current
    val groups = Ui.findDuplicates(m.book.list) { it.card }
    var ask by remember { mutableStateOf<List<Contact>?>(null) }
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton(back) { Icon(Ico["left"], "Back") }
            Text("Duplicates", style = MaterialTheme.typography.titleLarge)
        }
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            item { Text("Contacts with the same number, or the same full name. Merging shows them as one contact, as the phone's own Merge does; nothing is deleted.",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
            if (groups.isEmpty()) item { Text(if (m.canEdit) "No duplicates found." else "Allow Edit contacts to find duplicates you can merge.") }
            items(groups, key = { g -> g.joinToString(",") { it.id.toString() } }) { g ->
                Panel {
                    g.forEach { x ->
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.padding(vertical = 4.dp)) {
                            Avatar(x.name, x.phones.firstOrNull()?.value ?: "", size = 36.dp)
                            Column(Modifier.weight(1f)) {
                                Text(x.shown, fontWeight = FontWeight.SemiBold)
                                Text((x.phones.map { Ui.formatPhone(it.value) } + x.emails.map { it.value }).joinToString(" · ").ifEmpty { x.account },
                                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2)
                            }
                        }
                    }
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) { Button({ ask = g }, enabled = m.canEdit) { Text("Merge ${g.size}") } }
                }
            }
        }
    }
    ask?.let { g ->
        AlertDialog({ ask = null }, title = { Text("Merge ${g.size} contacts?") },
            text = { Text("${g.joinToString(", ") { it.shown }} will show as one contact. Nothing is deleted; the phone's Contacts app can separate them again.") },
            confirmButton = { TextButton({ ask = null; m.change("Merged", { PeopleData.merge(c, g) }) }) { Text("Merge") } },
            dismissButton = { TextButton({ ask = null }) { Text("Cancel") } })
    }
}
