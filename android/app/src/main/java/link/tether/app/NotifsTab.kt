package link.tether.app

import android.content.Intent
import android.net.Uri
import android.provider.Settings
import android.text.format.DateFormat
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import link.tether.protocol.Notifs
import link.tether.protocol.Notifs.Note
import link.tether.protocol.Ui

/** Whether Tether Link may read notifications (the phone's Notification access). */
fun notifAccess(c: android.content.Context) = Demo.on ||
    android.provider.Settings.Secure.getString(c.contentResolver, "enabled_notification_listeners")?.contains(c.packageName) == true

/** "Clears in 12 min", from the rule for this notification, or "". */
private fun clears(n: Note, now: Long): String {
    val d = Notifs.due(NotifCenter.rules, n) ?: return ""
    val left = Math.ceil((d - now) / 60_000.0).toLong()
    return if (left <= 0) "Clearing…" else if (left < 60) "Clears in $left min" else "Clears in ${Math.round(left / 60.0)} h"
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NotifsTab(a: ComponentActivity, settings: () -> Unit, links: (Note) -> List<Notifs.Link>, follow: (Notifs.Link, Note) -> Unit, rules: () -> Unit, history: () -> Unit) {
    val c = LocalContext.current
    var only by rememberSaveable { mutableStateOf("") }
    var shape by remember { mutableStateOf<Note?>(if (Demo.scene == "notifs-rule") NotifCenter.live.firstOrNull { it.kind == "promotions" } else null) }
    var askAll by remember { mutableStateOf(false) }
    var more by remember { mutableStateOf(false) }
    var allowed by remember { mutableStateOf(notifAccess(c)) }
    val snack = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(Unit) { while (true) { delay(30_000); now = System.currentTimeMillis(); allowed = notifAccess(c) } }
    LaunchedEffect(Unit) { NotifCenter.start(a) }
    val lifecycle = androidx.lifecycle.compose.LocalLifecycleOwner.current
    DisposableEffect(lifecycle) {
        val o = androidx.lifecycle.LifecycleEventObserver { _, e -> if (e == androidx.lifecycle.Lifecycle.Event.ON_RESUME) allowed = notifAccess(c) }
        lifecycle.lifecycle.addObserver(o); onDispose { lifecycle.lifecycle.removeObserver(o) }
    }
    val all = NotifCenter.live.sortedByDescending { it.time }
    val kinds = all.map { it.kind }.distinct()
    val shown = all.filter { only.isEmpty() || it.kind == only }

    fun dismiss(n: Note) {
        val row = NotifCenter.dismiss(n.key) ?: return
        val s = row.suggest!!
        scope.launch {
            val r = snack.showSnackbar("${Notifs.label(row.kind)} from ${row.app.ifEmpty { row.pkg }}: ${s.reason} Auto-dismiss them ${Notifs.afterLabel(s.after).lowercase()}?",
                "Auto-dismiss", withDismissAction = true, duration = SnackbarDuration.Long)
            if (r == SnackbarResult.ActionPerformed) NotifCenter.setRule(c, row.kind, row.pkg, row.app, s.after)
        }
    }

    Scaffold(
        topBar = { Column(Modifier.statusBarsPadding()) { TabTop("Notifications", settings) {
            // With large text the title needs the room: Dismiss all moves into the menu.
            val roomy = androidx.compose.ui.platform.LocalDensity.current.fontScale < 1.3f
            if (all.isNotEmpty() && roomy) TextButton({ askAll = true }) { Text("Dismiss all") }
            Box {
                IconButton({ more = true }) { Icon(Ico["dots"], "More") }
                DropdownMenu(more, { more = false }) {
                    if (all.isNotEmpty() && !roomy) DropdownMenuItem({ Text("Dismiss all") }, { more = false; askAll = true })
                    DropdownMenuItem({ Text("Auto-dismiss rules and suggestions") }, { more = false; rules() })
                    DropdownMenuItem({ Text("History") }, { more = false; history() })
                }
            }
        } } },
        snackbarHost = { SnackbarHost(snack) },
        contentWindowInsets = WindowInsets(0),
    ) { pad ->
        Column(Modifier.padding(pad).fillMaxSize()) {
            if (!allowed) return@Column Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("The phone's notifications appear here, sorted by kind, once Tether Link has Notification access. They stay on this phone.")
                Button({ runCatching { a.startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)) } }) { Text("Open Notification access") }
            }
            if (kinds.size > 1) Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                (listOf("" to "All") + kinds.map { it to Notifs.label(it) }).forEach { (k, t) -> FilterChip(only == k, { only = k }, { Text(t) }) }
            }
            if (shown.isEmpty()) Text(if (only.isNotEmpty()) "None of this kind right now." else "Nothing right now. New notifications on this phone appear here.",
                Modifier.padding(20.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                items(shown, key = { it.key }) { n -> NotifCard(a, n, now, links(n), { follow(it, n) }, { dismiss(n) }) { shape = n } }
            }
        }
    }
    if (askAll) AlertDialog({ askAll = false }, title = { Text("Dismiss all ${all.size} notifications?") },
        text = { Text("This is like Clear all on the phone; ongoing ones stay.") },
        confirmButton = { TextButton({ askAll = false; NotifCenter.dismissAll() }) { Text("Dismiss all") } },
        dismissButton = { TextButton({ askAll = false }) { Text("Cancel") } })
    shape?.let { n -> RuleDialog(n) { shape = null } }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun NotifCard(a: ComponentActivity, n: Note, now: Long, links: List<Notifs.Link>, follow: (Notifs.Link) -> Unit, dismiss: () -> Unit, like: () -> Unit) {
    val c = LocalContext.current
    var draft by rememberSaveable(n.key) { mutableStateOf("") }
    var note by remember(n.key) { mutableStateOf("") }
    Panel {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Avatar(n.app, size = 36.dp)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Row {
                    val cl = clears(n, now)
                    Text("${n.app} · ${Notifs.label(n.kind)}${if (cl.isNotEmpty()) " · $cl" else ""}", Modifier.weight(1f), style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                    Text(whenLabel(c, n.time, now), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                if (n.title.isNotEmpty()) Text(n.title, fontWeight = FontWeight.SemiBold)
                if (n.text.isNotEmpty()) LinkText(n.text) { NotifCenter.used(n.key) }
            }
        }
        if (n.reply) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedTextField(draft, { draft = it }, Modifier.weight(1f), placeholder = { Text("Reply") }, maxLines = 4)
            FilledIconButton({
                val t = draft.trim(); if (t.isEmpty()) return@FilledIconButton
                note = NotifCenter.reply(c, n, t).ifEmpty { draft = ""; "Handed to ${n.app}." }
            }, enabled = draft.isNotBlank()) { Icon(Ico["send"], "Send reply") }
        }
        if (note.isNotEmpty()) Text(note, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(0.dp)) {
            links.forEach { l -> FilledTonalButton({ follow(l) }) { Text(l.label) } }
            OutlinedButton(dismiss) { Text("Dismiss") }
            TextButton(like) { Text("Auto-dismiss like this…") }
        }
    }
}

/** Text with its web links tappable, as on the computer. */
@Composable
private fun LinkText(text: String, used: () -> Unit) {
    val color = MaterialTheme.colorScheme.primary
    val uri = androidx.compose.ui.platform.LocalUriHandler.current
    Text(buildAnnotatedString {
        Ui.linkify(text).forEach { seg ->
            val url = seg.url
            if (url == null) append(seg.text)
            else withLink(LinkAnnotation.Url(url, TextLinkStyles(SpanStyle(color = color, textDecoration = TextDecoration.Underline))) { used(); runCatching { uri.openUri(url) } }) { append(url) }
        }
    })
}

/** "Auto-dismiss notifications like this one", as on the computer. */
@Composable
private fun RuleDialog(n: Note, close: () -> Unit) {
    val c = LocalContext.current
    var scope by remember { mutableStateOf("both") }
    var after by remember { mutableIntStateOf(0) }
    var open by remember { mutableStateOf(false) }
    AlertDialog(close, title = { Text("Auto-dismiss notifications like this one") }, text = {
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            listOf("both" to "${Notifs.label(n.kind)} from ${n.app}", "app" to "Everything from ${n.app}", "kind" to "${Notifs.label(n.kind)} from any app").forEach { (k, t) ->
                Row(Modifier.fillMaxWidth().selectable(scope == k, role = Role.RadioButton) { scope = k }.padding(vertical = 2.dp), verticalAlignment = Alignment.CenterVertically) {
                    RadioButton(scope == k, null); Spacer(Modifier.width(8.dp)); Text(t)
                }
            }
            Box {
                OutlinedButton({ open = true }, Modifier.fillMaxWidth()) { Text("When: " + if (after < 0) "Never (keep)" else Notifs.afterLabel(after)) }
                DropdownMenu(open, { open = false }) {
                    Notifs.AFTER.forEach { (m, t) -> DropdownMenuItem({ Text(if (m < 0) "Never (keep, even if another rule says otherwise)" else t) }, { after = m; open = false }) }
                }
            }
            Text("Dismissing clears it on the phone. These rules are kept on this phone and work without the computer; the computer's own rules still apply too.",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }, confirmButton = { TextButton({
        NotifCenter.setRule(c, if (scope == "app") "" else n.kind, if (scope == "kind") "" else n.pkg, if (scope == "kind") "" else n.app, after); close()
    }) { Text("Save rule") } }, dismissButton = { TextButton(close) { Text("Cancel") } })
}

/** The phone's auto-dismiss rules, and what the history suggests. */
@Composable
fun NotifRules(back: () -> Unit) {
    BackHandler(onBack = back)
    val c = LocalContext.current
    NotifCenter.learned // read so the list follows what is learned
    val rows = remember(NotifCenter.learned, NotifCenter.rules) { NotifCenter.rows() }
    val offers = rows.filter { it.suggest != null && Notifs.ruleFor(NotifCenter.rules, it.pkg, it.kind) == null }
    var askForget by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
        Row(Modifier.fillMaxWidth().padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton(back) { Icon(Ico["left"], "Back") }
            Text("Auto-dismiss", style = MaterialTheme.typography.titleLarge)
        }
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            item { Text("Rules", fontWeight = FontWeight.SemiBold) }
            if (NotifCenter.rules.isEmpty()) item { Text("No rules yet. Use \"Auto-dismiss like this…\" on a notification, or a suggestion below.", color = MaterialTheme.colorScheme.onSurfaceVariant) }
            items(NotifCenter.rules, key = { "r${it.kind}|${it.pkg}" }) { r ->
                Panel {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text(listOfNotNull(if (r.kind.isEmpty()) "Everything" else Notifs.label(r.kind), if (r.app.isNotEmpty() || r.pkg.isNotEmpty()) "from ${r.app.ifEmpty { r.pkg }}" else "from any app").joinToString(" "))
                            Text(if (r.after < 0) "Kept" else Notifs.afterLabel(r.after), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        TextButton({ NotifCenter.setRule(c, r.kind, r.pkg, r.app, null) }) { Text("Remove") }
                    }
                }
            }
            item { Spacer(Modifier.height(8.dp)); Text("Suggestions", fontWeight = FontWeight.SemiBold) }
            if (offers.isEmpty()) item { Text("None yet. Tether Link counts how you handle each app's notifications (counts only, never their words) and suggests a rule once the pattern is clear. Calls and messages are never suggested.",
                color = MaterialTheme.colorScheme.onSurfaceVariant) }
            items(offers, key = { "s${it.pkg}|${it.kind}" }) { r ->
                Panel {
                    Text("${Notifs.label(r.kind)} from ${r.app.ifEmpty { r.pkg }}", fontWeight = FontWeight.SemiBold)
                    Text(r.suggest!!.reason, style = MaterialTheme.typography.bodySmall)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button({ NotifCenter.setRule(c, r.kind, r.pkg, r.app, r.suggest!!.after) }) { Text("Auto-dismiss ${Notifs.afterLabel(r.suggest!!.after).lowercase()}") }
                        TextButton({ NotifCenter.setRule(c, r.kind, r.pkg, r.app, -1) }) { Text("Keep them") }
                    }
                }
            }
            item {
                Spacer(Modifier.height(8.dp))
                Text("Seen so far", fontWeight = FontWeight.SemiBold)
            }
            items(rows.take(30), key = { "p${it.pkg}|${it.kind}" }) { r ->
                val t = r.tally
                Text("${r.app.ifEmpty { r.pkg }} · ${Notifs.label(r.kind)}: ${t.seen} seen, ${t.opened} opened, ${t.dismissed + t.cleared} cleared${if (t.auto > 0) ", ${t.auto} auto" else ""}",
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (rows.isNotEmpty()) item { TextButton({ askForget = true }) { Text("Forget what was learned") } }
        }
    }
    if (askForget) AlertDialog({ askForget = false }, title = { Text("Forget what was learned?") }, text = { Text("The counts start again. Rules stay.") },
        confirmButton = { TextButton({ askForget = false; NotifCenter.forgetLearned() }) { Text("Forget") } }, dismissButton = { TextButton({ askForget = false }) { Text("Cancel") } })
}

/** Notifications that have gone in the last week, kept only on this phone. */
@Composable
fun NotifHistory(back: () -> Unit) {
    BackHandler(onBack = back)
    val c = LocalContext.current
    var askClear by remember { mutableStateOf(false) }
    val list = NotifCenter.history
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
        Row(Modifier.fillMaxWidth().padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton(back) { Icon(Ico["left"], "Back") }
            Text("History", style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
            if (list.isNotEmpty()) TextButton({ askClear = true }) { Text("Clear") }
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("Keep a history on this phone (${NotifCenter.DAYS} days, at most ${NotifCenter.MAX}; sign-in codes without the code)", Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
            Switch(NotifCenter.keepHistory, { NotifCenter.setKeepHistory(c, it) }, Modifier.semantics { contentDescription = "Keep a history" })
        }
        if (list.isEmpty()) Text(if (NotifCenter.keepHistory) "Nothing yet. Notifications appear here once they are gone." else "History is off.",
            Modifier.padding(20.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp)) {
            list.forEachIndexed { i, p ->
                val day = dayLabel(c, p.ended)
                if (i == 0 || dayLabel(c, list[i - 1].ended) != day) item(key = "d$i") {
                    Text(day, Modifier.padding(start = 4.dp, top = 12.dp, bottom = 4.dp), style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                item(key = "h$i") {
                    Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Avatar(p.note.app, size = 32.dp)
                        Column(Modifier.weight(1f)) {
                            Text("${p.note.app} · ${Notifs.label(p.kind)}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            if (p.note.title.isNotEmpty()) Text(p.note.title, fontWeight = FontWeight.SemiBold, maxLines = 1)
                            if (p.note.text.isNotEmpty()) Text(p.note.text, maxLines = 2, style = MaterialTheme.typography.bodyMedium)
                            Text("${NotifCenter.howLabel(p.how)} · ${DateFormat.getTimeFormat(c).format(p.ended)}", style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                }
            }
        }
    }
    if (askClear) AlertDialog({ askClear = false }, title = { Text("Clear the history?") }, text = { Text("It is deleted from this phone.") },
        confirmButton = { TextButton({ askClear = false; NotifCenter.clearHistory() }) { Text("Clear") } }, dismissButton = { TextButton({ askClear = false }) { Text("Cancel") } })
}
