package link.tether.protocol

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/** The phone's quality rules match the computer's (desktop/src/adapt.test.js, details.test.js). */
class QualityTest {
    @Test fun settings_become_sender_limits() {
        assertEquals(Quality.Limits(1280, 720, 30, 1_500_000, 15, 2_500_000), Quality.limits(720, 30, false))
        assertEquals(Quality.Limits(960, 540, 24, 900_000, 15, 2_500_000), Quality.limits(540, 24, false))
        // Data saver: a small, slow camera and a share at 5 pictures a second, whatever is set.
        assertEquals(Quality.Limits(640, 360, 15, 300_000, 5, 500_000), Quality.limits(720, 30, true))
        // Values that are not offered fall back to the defaults.
        assertEquals(Quality.limits(720, 30, false), Quality.limits(4320, 120, false))
    }

    @Test fun pictures_stop_after_4_s_too_slow_come_back_when_there_is_room_and_are_retried() {
        val f = Quality.Fallback()
        assertTrue(f.step(150_000, 0))
        assertTrue(f.step(150_000, 3_000))
        assertFalse(f.step(150_000, 4_000))
        assertFalse(f.step(500_000, 5_000))
        assertTrue(f.step(500_000, 9_000))
        // Paused again; no room comes back, but it is tried again after 20 s.
        f.step(100_000, 10_000); assertFalse(f.step(100_000, 14_000))
        assertFalse(f.step(100_000, 33_000))
        assertTrue(f.step(100_000, 34_000))
        // Turned off in Settings: never paused.
        val off = Quality.Fallback(enabled = false)
        off.step(0, 0); assertTrue(off.step(0, 60_000))
    }

    @Test fun call_details_through_a_relay_in_words_and_numbers() {
        val d = CallDetails.lines(CallDetails.Snapshot(
            path = "relay", relay = CallDetails.redact("203.0.113.9", 3478), rttMs = 42, lossIn = 0.05, lossOut = 0.004, jitterMs = 3.4,
            sendKbps = 940.0, recvKbps = 1138.0, allowKbps = 1800.0, myCam = CallDetails.Pic(1280, 720, 30.0),
            theirCam = CallDetails.Pic(640, 360, 29.5), encoder = "hardware")).toMap()
        assertEquals("Through a relay (203.0.x.x:3478)", d["Connection"])
        assertEquals("42 ms", d["Round trip"])
        assertEquals("coming in 5.0%, going out 0.4%", d["Packets lost"])
        assertEquals("3.4 ms", d["Jitter"])
        assertEquals("940 kbit/s (the connection allows 1.8 Mbit/s)", d["Sending"])
        assertEquals("1.1 Mbit/s", d["Receiving"])
        assertEquals("1280×720, 30 per second", d["Your camera"])
        assertEquals("640×360, 29.5 per second", d["Their camera"])
        assertEquals("none", d["Their shared screen"])
        assertEquals("VP8 pictures, Opus sound; hardware encoder", d["Codecs"])
        assertTrue(d["Encryption"]!!.contains("DTLS-SRTP end to end"))
    }

    @Test fun through_the_server_a_paused_camera_and_nothing_yet() {
        val d = CallDetails.lines(CallDetails.Snapshot(path = "server", camPaused = true)).toMap()
        assertEquals("Through the group-call server", d["Connection"])
        assertTrue(d["Your camera"]!!.startsWith("paused"))
        assertTrue(d["Encryption"]!!.contains("end to end with the call’s key"))
        val e = CallDetails.lines(CallDetails.Snapshot()).toMap()
        assertEquals("Connecting", e["Connection"])
        assertEquals("–", e["Round trip"])
    }

    @Test fun addresses_are_shown_only_in_part() {
        assertEquals("198.51.x.x:3478", CallDetails.redact("198.51.100.20", 3478))
        assertEquals("2001:db8:…:3478", CallDetails.redact("2001:0db8:0000:0000:0000:0000:0000:0001", 3478))
        assertEquals("2001:db8:…", CallDetails.redact("[2001:db8::7]", null))
        assertEquals("hidden", CallDetails.redact("relay.example.test", 3478))
    }
}
