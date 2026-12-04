package link.tether.app

import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import link.tether.protocol.Ui

/** The five tabs, as on the computer. */
private val TABS = listOf("chats" to "Chats", "calls" to "Calls", "contacts" to "Contacts", "video" to "Video", "notifs" to "Notifications")
private val ICONS = mapOf("chats" to "chat", "calls" to "phone", "contacts" to "people", "video" to "video", "notifs" to "bell")

/**
 * The phone app's main screen: Chats, Calls, Contacts, Video and Notifications, with Settings
 * (what the main screen used to be) behind the gear. Demo scenes pick the tab and what is open.
 */
@Composable
fun Home(a: ComponentActivity) {
    val scene = Demo.scene ?: VideoDemo.scene
    // A video demo scene sets up the Video tab's contacts and sheets before it is first drawn.
    remember { if (scene?.startsWith("video-") == true) VideoDemo.start(a) }
    var tab by rememberSaveable { mutableStateOf(when {
        scene == null -> "chats"
        scene.startsWith("video-") -> "video"
        scene.startsWith("calls") -> "calls"
        scene.startsWith("contact") -> "contacts"
        scene.startsWith("notifs") -> "notifs"
        else -> "chats"
    }) }
    var settings by rememberSaveable { mutableStateOf(Demo.settings) }
    val model = remember { ChatModel(a) }
    var thread by rememberSaveable { mutableStateOf(when (scene) { "chat" -> 101L; "chat-picture" -> 102L; "chat-group" -> 103L; "chat-rcs" -> 104L; else -> null }) }
    var composing by rememberSaveable { mutableStateOf(scene == "chat-new") }
    var textTo by remember { mutableStateOf<List<Ui.Person>>(emptyList()) }
    WatchTexts(model)
    val people = remember { PeopleModel(a) }
    WatchPeople(people)
    var contact by rememberSaveable { mutableStateOf(if (scene == "contact" || scene == "contact-edit") 1L else null) }
    var draft by remember { mutableStateOf<Draft?>(null) }
    var duplicates by rememberSaveable { mutableStateOf(scene == "contacts-duplicates") }
    LaunchedEffect(people.loaded) {
        if (scene == "contact-edit" && draft == null) people.byId(1)?.let { draft = PeopleData.draft(it) }
        if (scene == "contact-new" && draft == null) draft = Draft(phones = listOf(CVal("(801) 555-0130", "mobile")))
    }
    // Message from Calls or Contacts: a chat with that number, or a new one.
    val text = { n: String ->
        val same = model.threads.firstOrNull { !it.group && it.addresses.size == 1 && Ui.numberKey(it.addresses[0]) == Ui.numberKey(n) }
        tab = "chats"; contact = null
        if (same != null) thread = same.id else { textTo = listOf(Ui.Person(ChatData.nameOf(a, n) ?: "", n)); composing = true }
    }
    val addContact = { n: String -> draft = Draft(phones = listOf(CVal(n, "mobile"))) }
    remember { NotifCenter.start(a) }
    remember { if (!Demo.on) Video.preload(a) }
    var notifRules by rememberSaveable { mutableStateOf(scene == "notifs-rules") }
    var notifHistory by rememberSaveable { mutableStateOf(scene == "notifs-history") }
    val notifLinks = { n: link.tether.protocol.Notifs.Note ->
        link.tether.protocol.Notifs.links(n, model.threads.map { link.tether.protocol.Notifs.Chat(it.id, it.title, it.addresses, it.group) }) { name ->
            people.book.list.firstOrNull { it.name.equals(name, true) }?.phones?.firstOrNull()?.value ?: ""
        }
    }
    val follow = { l: link.tether.protocol.Notifs.Link, n: link.tether.protocol.Notifs.Note ->
        if (l.to != "phone") NotifCenter.used(n.key)
        when (l.to) {
            "chat" -> { tab = "chats"; thread = l.thread }
            "text" -> text(l.number!!)
            "call" -> placeCall(a, l.number!!)
            "calls" -> tab = "calls"
            else -> if (!NotifCenter.open(a, n)) android.widget.Toast.makeText(a, "${n.app} has nothing to open for this one.", android.widget.Toast.LENGTH_SHORT).show()
        }
    }
    // The video side runs while the app is open, as the old Video calls screen did.
    LaunchedEffect(tab) { if (tab == "video" && !VideoDemo.start(a) && !Demo.on) Video.start(a) }

    if (settings) {
        BackHandler { settings = false }
        return Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) { SettingsScreen(a) { settings = false } }
    }
    if (notifRules) return Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) { NotifRules { notifRules = false } }
    if (notifHistory) return Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) { NotifHistory { notifHistory = false } }
    draft?.let { d -> return Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        ContactForm(people, d, { draft = null }) { id -> draft = null; if (id != 0L) contact = id }
    } }
    if (duplicates) return Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) { DuplicatesScreen(people) { duplicates = false } }
    contact?.let { id -> people.byId(id) }?.let { x -> return Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        ContactScreen(a, people, x, { contact = null }, { draft = it }, text)
    } }
    val open = thread?.let { id -> model.threads.firstOrNull { it.id == id } }
    if (tab == "chats" && open != null) return ChatScreen(a, model, open, { thread = null }, { placeCall(a, it) }) { n ->
        thread = null; textTo = listOf(Ui.Person(ChatData.nameOf(a, n) ?: "", n)); composing = true
    }
    if (tab == "chats" && composing) return NewChat(a, model, textTo, { composing = false; textTo = emptyList() }) { id -> composing = false; textTo = emptyList(); thread = id }

    val openSettings = { settings = true }
    Scaffold(
        bottomBar = {
            NavigationBar {
                TABS.forEach { (k, label) ->
                    val badge = when (k) { "chats" -> model.threads.count { it.unread > 0 }; "notifs" -> NotifCenter.live.size; else -> 0 }
                    // With very large text the five labels do not fit: only the chosen tab shows its label, and the icons say what they are.
                    val roomy = androidx.compose.ui.platform.LocalDensity.current.fontScale < 1.3f
                    val desc = if (roomy) null else label + if (badge > 0) ", $badge" else ""
                    NavigationBarItem(tab == k, { tab = k }, {
                        if (badge > 0) BadgedBox({ Badge { Text("$badge") } }) { Icon(Ico[ICONS[k]!!], desc) } else Icon(Ico[ICONS[k]!!], desc)
                    }, label = { Text(label, maxLines = 1, softWrap = false) }, alwaysShowLabel = roomy)
                }
            }
        },
    ) { pad ->
        // Only the tab bar's height is taken here; each tab keeps the status bar's space itself.
        val below = PaddingValues(bottom = pad.calculateBottomPadding())
        Box(Modifier.padding(below).consumeWindowInsets(below).fillMaxSize()) {
            when (tab) {
                "chats" -> ChatList(a, model, openSettings, { thread = it.id }) { composing = true }
                "video" -> Column(Modifier.statusBarsPadding()) {
                    VideoHome(a) {
                        Row(verticalAlignment = androidx.compose.ui.Alignment.CenterVertically) {
                            Text("Video", style = MaterialTheme.typography.headlineSmall, fontWeight = androidx.compose.ui.text.font.FontWeight.SemiBold, modifier = Modifier.weight(1f))
                            IconButton(openSettings) { Icon(Ico["gear"], "Settings") }
                        }
                    }
                }
                "calls" -> CallsTab(a, people, openSettings, { contact = it }, addContact, text)
                "contacts" -> ContactsTab(people, openSettings, { contact = it }, { draft = Draft(phones = listOf(CVal("", "mobile"))) }) { duplicates = true }
                else -> NotifsTab(a, openSettings, notifLinks, follow, { notifRules = true }) { notifHistory = true }
            }
        }
    }
}
