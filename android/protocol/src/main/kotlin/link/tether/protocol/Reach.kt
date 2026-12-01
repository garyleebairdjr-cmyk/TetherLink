package link.tether.protocol

/** Explains, in words for the user, why the paired computer could not be reached. */
object Reach {
    fun explain(computer: String, errors: List<Throwable>, wifi: Boolean, bluetooth: Boolean): String {
        val also = if (bluetooth) "" else " Bluetooth is not available as a backup."
        return when {
            errors.any(::otherIdentity) -> "Tether Link on $computer is not the copy this phone is paired with. Unpair here, then pair again."
            // Something at the computer's address answered, but nothing is listening there.
            errors.any(::refused) -> "Tether Link is not open on $computer. Open it there to reconnect.$also"
            !wifi -> "This phone is not on Wi-Fi. Join the same network as $computer.$also"
            errors.any { it is java.net.SocketTimeoutException || it is java.net.ConnectException || it is java.net.NoRouteToHostException } || errors.isEmpty() ->
                "Cannot reach $computer. It may be off, asleep or on another network, or its firewall may be blocking Tether Link.$also"
            else -> "Could not make a secure connection to $computer. Restart Tether Link there.$also"
        }
    }

    private fun otherIdentity(e: Throwable) = generateSequence(e) { it.cause }.take(6).any { it is java.security.cert.CertificateException }
    private fun refused(e: Throwable): Boolean =
        generateSequence(e) { it.cause }.take(5).any { x -> x.message.orEmpty().let { "ECONNREFUSED" in it || "refused" in it.lowercase() } && x !is ProtocolException }
}
