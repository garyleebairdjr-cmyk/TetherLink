package link.tether.protocol

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import link.tether.protocol.Ui.Person
import link.tether.protocol.Ui.Seg

/** The phone's screens follow the desktop's rules: the same cases as desktop/src/lib.test.js. */
class UiTest {
    @Test fun links_are_found_and_nothing_else_becomes_one() {
        assertEquals(listOf(Seg("see "), Seg("https://a.b/c?d=1", "https://a.b/c?d=1"), Seg(", ok")), Ui.linkify("see https://a.b/c?d=1, ok"))
        assertEquals(listOf(Seg("javascript:alert(1) <b>x</b>")), Ui.linkify("javascript:alert(1) <b>x</b>"))
    }

    @Test fun a_chat_is_answered_through_messages_first_then_by_sms() {
        assertEquals("reply", Ui.sendModes(false, true, true, true)[0].mode)
        assertEquals(listOf("Send as SMS"), Ui.sendModes(false, true, false, false).map { it.label })
        assertEquals(emptyList(), Ui.sendModes(true, false, false, false))
        assertEquals("Send as group MMS", Ui.sendModes(true, true, false, false)[0].label)
        assertEquals("Notification was dismissed; this may not work.", Ui.sendModes(false, false, true, false)[0].note)
    }

    @Test fun numbers_are_dialable_only_when_they_are_numbers() {
        assertEquals("+15550100123", Ui.dialable(" +1 (555) 010-0123 "))
        for (bad in listOf("", "*21*5550100#", "#31#5", "5550100,1", "mom", "1", "1+2", "1234567890123456")) assertNull(Ui.dialable(bad), bad)
        assertEquals("+15550100123", Ui.dialable(Ui.formatPhone("+15550100123")))
    }

    @Test fun people_are_found_by_name_or_by_digits() {
        val rows = listOf(Person("Ana", "+1 555-0100"), Person("", "5550199"))
        assertEquals(listOf(rows[0]), Ui.findPeople(rows, "an"))
        assertEquals(rows, Ui.findPeople(rows, "555-01"))
        assertEquals(emptyList(), Ui.findPeople(rows, "zed"))
        assertEquals(rows, Ui.findPeople(rows, " "))
    }

    @Test fun calls_initials_phones_and_clocks_read_as_on_the_computer() {
        assertEquals("Missed", Ui.callKind("missed", 0))
        assertEquals("Outgoing · 2 min", Ui.callKind("outgoing", 125))
        assertEquals(listOf("AL", "A", "", "", "B"), listOf("Ana Lopez", "ana", "+1 555", "", "🙂 Bo").map(Ui::initials))
        assertEquals(listOf("+1 (555) 010-0123", "(555) 010-0123", "555-0100", "88022", "+447700900123"),
            listOf("+15550100123", "5550100123", "5550100", "88022", "+447700900123").map(Ui::formatPhone))
        assertEquals(listOf("1:05", "1:01:01", "0:00"), listOf(65000L, 3661000L, -5L).map(Ui::clock))
    }

    @Test fun messages_are_grouped_by_day_and_sender() {
        val t = 1_772_355_600_000L // 1 March 2026, 9:00 UTC
        val dates = listOf(t, t + 1000, t + 2000, t + 86_400_000)
        val places = Ui.layout(dates, List(4) { false }, listOf("a", "a", "b", "b")) { it / 86_400_000 }
        assertEquals(listOf(true to true, false to false, false to true, true to true), places.map { it.day to it.first })
    }

    @Test fun number_keys_match_the_same_number_written_differently() {
        assertEquals(Ui.numberKey("+15550100123"), Ui.numberKey("(555) 010-0123"))
        assertEquals("", Ui.numberKey("12"))
    }

    @Test fun recipients_come_from_the_address_book_or_a_typed_number() {
        val people = listOf(Person("Ana Lopez", "+1 555-010-0123", "mobile", 1), Person("Ana Lopez", "5550100124", "work", 1))
        assertEquals(listOf("+1 555-010-0123", "5550100124"), Ui.suggest(people, "ana").map { it.number })
        assertEquals(listOf("5550100124"), Ui.suggest(people, "ana", listOf(Person("", "5550100123"))).map { it.number })
        assertEquals(listOf("5550199" to "new number"), Ui.suggest(people, "555 0199").map { it.number to it.label })
        assertEquals(1, Ui.suggest(people, "0123").size)
        assertEquals(emptyList(), Ui.suggest(people, ""))
    }

    @Test fun colours_are_steady_per_person() {
        assertEquals(23, Ui.hue("Jordan Lee")) // the same as the desktop's hue()
        assertEquals(7, Ui.hue(""))
    }
}
