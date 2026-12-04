package link.tether.app

import android.content.Intent
import android.net.Uri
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
        else -> "chats"
    }) }
    var settings by rememberSaveable { mutableStateOf(Demo.settings) }
    val model = remember { ChatModel(a) }
    var thread by rememberSaveable { mutableStateOf(when (scene) { "chat" -> 101L; "chat-picture" -> 102L; "chat-group" -> 103L; "chat-rcs" -> 104L; else -> null }) }
    var composing by rememberSaveable { mutableStateOf(scene == "chat-new") }
    var textTo by remember { mutableStateOf<List<Ui.Person>>(emptyList()) }
    WatchTexts(model)
    // The video side runs while the app is open, as the old Video calls screen did.
    LaunchedEffect(tab) { if (tab == "video" && !VideoDemo.start(a) && !Demo.on) Video.start(a) }

    if (settings) {
        BackHandler { settings = false }
        return Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) { SettingsScreen(a) { settings = false } }
    }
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
                    val badge = if (k == "chats") model.threads.count { it.unread > 0 } else 0
                    NavigationBarItem(tab == k, { tab = k }, {
                        if (badge > 0) BadgedBox({ Badge { Text("$badge") } }) { Icon(Ico[ICONS[k]!!], null) } else Icon(Ico[ICONS[k]!!], null)
                    }, label = { Text(label, maxLines = 1) })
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
                "calls" -> Later("Calls", openSettings, "Your call log, a dial pad, and calling back or texting from it.",
                    "Open the Phone app") { a.startActivity(Intent(Intent.ACTION_DIAL)) }
                "contacts" -> Later("Contacts", openSettings, "Searching, viewing, adding and editing the phone's contacts, with their pictures.",
                    "Open the phone's contacts") { runCatching { a.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse("content://contacts/people/"))) } }
                else -> Later("Notifications", openSettings, "The phone's notifications sorted by kind, with reply, open, dismiss and auto-dismiss rules.", null) {}
            }
        }
    }
}

/** A tab that is not built yet: said plainly, with where to go meanwhile. */
@Composable
private fun Later(title: String, settings: () -> Unit, what: String, go: String?, onGo: () -> Unit) = Column(Modifier.statusBarsPadding()) {
    TabTop(title, settings)
    Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text("Not built yet. Coming next: $what")
        if (go != null) OutlinedButton(onGo) { Text(go) }
    }
}
