package link.tether.protocol

/** Which numbers the computer may ask the phone to call. */
object Dial {
    private val EMERGENCY = setOf("911", "112", "999", "000", "110", "118", "119", "111", "08")

    /**
     * The number to dial, or null. Codes with * or # are refused: they can change settings such
     * as call forwarding. Emergency numbers are refused separately, see [emergency].
     */
    fun clean(text: String): String? {
        val s = text.filterNot { it in " -(). " }
        val digits = s.removePrefix("+")
        return s.takeIf { digits.length in 2..15 && digits.all { c -> c in '0'..'9' } }
    }
    fun emergency(number: String) = number in EMERGENCY
}
