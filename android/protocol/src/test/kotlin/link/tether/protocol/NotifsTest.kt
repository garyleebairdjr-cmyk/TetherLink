package link.tether.protocol

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue
import link.tether.protocol.Notifs.Note
import link.tether.protocol.Notifs.Rule
import link.tether.protocol.Notifs.Tally

/** The same cases as desktop/src-tauri/src/kinds.rs, patterns.rs and desktop/src/lib.test.js. */
class NotifsTest {
    private fun n(pkg: String, cat: String, chan: String, title: String, text: String, time: Long = 1_000) = Note("$pkg|$title", pkg, "", title, text, time, cat, chan)
    private fun kind(pkg: String, cat: String, chan: String, title: String, text: String) = n(pkg, cat, chan, title, text).kind

    @Test fun kinds_from_category_app_channel_and_words() {
        assertEquals("codes", kind("com.google.android.apps.messaging", "msg", "", "Bank", "Your verification code is 482913"))
        assertEquals("messages", kind("com.google.android.apps.messaging", "msg", "", "Ana", "Dinner at 7?"))
        assertEquals("messages", kind("com.whatsapp", "", "", "Ana", "hi"))
        assertEquals("calls", kind("com.google.android.dialer", "", "", "Missed call", "Ana"))
        assertEquals("email", kind("com.google.android.gm", "email", "", "Boss", "Re: plan"))
        assertEquals("deliveries", kind("com.amazon.mShop.android.shopping", "", "", "Delivered", "Your package was delivered"))
        assertEquals("promotions", kind("com.amazon.mShop.android.shopping", "", "", "Deal", "Save 30% off today"))
        assertEquals("promotions", kind("com.some.shop", "", "marketing_push", "Hey", "New arrivals"))
        assertEquals("social", kind("com.instagram.android", "social", "", "ana liked your photo", ""))
        assertEquals("calendar", kind("com.google.android.calendar", "event", "", "Standup", "in 10 minutes"))
        assertEquals("media", kind("com.spotify.music", "transport", "", "Song", "Artist"))
        assertEquals("system", kind("com.android.vending", "", "", "Apps updated", "3 apps"))
        assertEquals("other", kind("com.example.app", "", "", "Hello", "World"))
    }

    @Test fun numbers_that_are_not_codes() {
        assertTrue(!Notifs.codeNumber("total 1,250.00 at 10:30"))
        assertTrue(!Notifs.codeNumber("call 5551234567"))
        assertTrue(Notifs.codeNumber("g-482913 is your code"))
        assertTrue(Notifs.codeNumber("your code is 482913."))
        assertEquals("codes", kind("com.example.bank", "", "", "Sign-in code", "Your code is 482913. Don't share it."))
        assertEquals("other", kind("com.bank", "", "", "Login", "New login from Chrome"))
    }

    @Test fun most_specific_rule_wins_and_keep_is_an_exception() {
        val rules = listOf(Rule("promotions", "", "", 0), Rule("", "com.shop", "", -1), Rule("promotions", "com.other", "", 60))
        fun promo(pkg: String) = n(pkg, "promo", "", "Sale", "Big sale")
        assertEquals(1_000L, Notifs.due(rules, promo("com.any")))
        assertNull(Notifs.due(rules, promo("com.shop")))
        assertEquals(1_000L + 3_600_000, Notifs.due(rules, promo("com.other")))
        assertNull(Notifs.due(rules, n("com.any", "", "", "Hi", "there")))
    }

    @Test fun one_rule_per_app_and_kind() {
        val rules = listOf(Rule("promotions", "", "", 0), Rule("", "com.shop", "", -1))
        assertEquals(listOf(-1, 60), Notifs.withRule(rules, "promotions", "", "", 60).map { it.after })
        assertEquals(listOf(rules[0]), Notifs.withRule(rules, "", "com.shop", "", null))
        assertEquals(rules, Notifs.rulesFromJson(Notifs.rulesToJson(rules)))
    }

    @Test fun sweeps_when_due_and_does_not_nag() {
        val rules = listOf(Rule("promotions", "", "", 5))
        val list = listOf(n("com.shop", "promo", "", "Sale", "Big sale"))
        val s = Notifs.Sweeper()
        assertTrue(s.sweep(list, rules, 1_000).isEmpty())
        assertEquals(1, s.sweep(list, rules, 1_000 + 300_000).size)
        assertTrue(s.sweep(list, rules, 1_000 + 310_000).isEmpty())
        assertEquals(1, s.sweep(list, rules, 1_000 + 920_000).size)
        // A key that comes back with a new time is a new notification.
        assertEquals(1, s.sweep(listOf(list[0].copy(time = 2_000_000)), rules, 2_000_000 + 300_000).size)
    }

    @Test fun notifications_link_to_their_chat_a_new_text_a_call_back_or_the_phone() {
        val threads = listOf(Notifs.Chat(4, "Ana", listOf("+1 555 010 0101"), false), Notifs.Chat(9, "Family", listOf("1", "2"), true))
        val gm = "com.google.android.apps.messaging"
        fun to(pkg: String, title: String = "", text: String = "", number: String = "", thread: Long? = null, cat: String = "", open: Boolean = false, numberOf: (String) -> String = { "" }) =
            Notifs.links(Note("k", pkg, "App", title, text, 0, cat, "", number, thread, false, open), threads, numberOf).map { it.to to (it.thread?.toString() ?: it.number ?: "") }
        assertEquals(listOf("chat" to "9", "phone" to ""), to(gm, thread = 9, cat = "msg", open = true))
        assertEquals(listOf("chat" to "4"), to(gm, number = "5550100101", cat = "msg"))
        assertEquals(listOf("chat" to "9"), to(gm, title = "Family", cat = "msg"))
        assertEquals(listOf("text" to "+15550109999"), to(gm, number = "+15550109999", cat = "msg"))
        assertEquals(listOf("call" to "5550100101", "chat" to "4"), to("com.google.android.dialer", "Missed call", "Ana") { if (it == "Ana") "5550100101" else "" })
        assertEquals(listOf("calls" to ""), to("com.google.android.dialer", "Missed call", "Unknown"))
        assertEquals(listOf("text" to "+15550102222", "phone" to ""), to("com.whatsapp", "Bo", number = "+15550102222", open = true))
        assertEquals(emptyList(), to("com.shop", "Sale", cat = "promo"))
    }

    private fun promo(key: String, time: Long) = Note(key, "com.shop", "Shop", "Sale", "x", time, "promo")

    @Test fun repeats_are_not_counted_twice_and_what_was_done_is_counted_once() {
        val b = Notifs.Patterns()
        b.posted(promo("a", 1)); b.posted(promo("a", 1)); b.posted(promo("z", 2))
        assertEquals(2, b.groups["com.shop|promotions"]!!.seen)
        val c = Notifs.Patterns()
        c.posted(promo("a", 0)); c.acted("a", "dismiss"); c.acted("a", "dismiss"); c.removed("a", 1_000)
        c.posted(promo("b", 0)); c.removed("b", 30_000)
        c.posted(promo("c", 0)); c.removed("c", 600_000)
        val t = c.groups["com.shop|promotions"]!!
        assertEquals(listOf(1, 2, 1), listOf(t.dismissed, t.cleared, t.quick)); assertEquals(630_000L, t.livedMs)
        assertEquals(c.groups, Notifs.Patterns.fromJson(c.toJson()).groups)
    }

    @Test fun suggestions_follow_the_history() {
        fun t(seen: Int, dismissed: Int, cleared: Int, quick: Int, opened: Int, lived: Long) = Tally(seen = seen, dismissed = dismissed, cleared = cleared, quick = quick, opened = opened, livedMs = lived)
        assertEquals(0, Notifs.suggest("promotions", t(10, 6, 3, 3, 0, 0))!!.after)
        assertEquals(60, Notifs.suggest("promotions", t(10, 0, 9, 1, 0, 9L * 30 * 60_000))!!.after)
        assertEquals(1440, Notifs.suggest("promotions", t(10, 0, 9, 0, 0, 9L * 600 * 60_000))!!.after)
        assertNull(Notifs.suggest("promotions", t(10, 9, 0, 0, 3, 0)))
        assertNull(Notifs.suggest("promotions", t(10, 3, 0, 0, 0, 0)))
        assertNull(Notifs.suggest("promotions", t(3, 3, 0, 0, 0, 0)))
        assertNull(Notifs.suggest("messages", t(50, 50, 0, 0, 0, 0)))
        assertEquals(15, Notifs.suggest("codes", t(3, 0, 0, 0, 0, 0))!!.after)
    }
}
