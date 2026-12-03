package link.tether.protocol

import java.util.concurrent.ConcurrentLinkedQueue
import kotlin.test.fail

/**
 * What the phone's call code logs during a test. After each test: no session description, no ICE
 * candidate and no long encoded blob (media or keys) may be among it (scripts/check-no-media.py
 * checks the desktop's logs the same way).
 */
class LogWatch {
    private val lines = ConcurrentLinkedQueue<String>()
    val log: (String) -> Unit = { lines.add(it); System.err.println(it) }
    fun assertClean() {
        val bad = lines.filter { SDP.containsMatchIn(it) || BLOB.containsMatchIn(it) }
        if (bad.isNotEmpty()) fail("the call code logged descriptions, candidates or blobs:\n" + bad.joinToString("\n") { it.take(200) })
    }
    companion object {
        private val SDP = Regex("""(^|[\s"'\\])(v=0|o=- \d|a=candidate|a=ice-ufrag|a=ice-pwd|a=fingerprint|m=(audio|video|application) \d)|candidate:\d+ \d+ (udp|tcp) |\btyp (host|srflx|relay|prflx)\b""", RegexOption.IGNORE_CASE)
        private val BLOB = Regex("""[A-Za-z0-9+/_-]{400,}""")
    }
}
