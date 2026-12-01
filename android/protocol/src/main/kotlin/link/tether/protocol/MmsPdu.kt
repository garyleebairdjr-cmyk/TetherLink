package link.tether.protocol

import java.io.ByteArrayOutputStream

/** Encodes a text-only M-Send.req (OMA MMS 1.2 encapsulation) for group texts. */
object MmsPdu {
    fun textMessage(to: List<String>, text: String, transactionId: String): ByteArray {
        require(to.isNotEmpty() && text.isNotEmpty())
        val o = ByteArrayOutputStream()
        fun b(vararg v: Int) = v.forEach(o::write)
        b(0x8C, 0x80)                                  // X-Mms-Message-Type: m-send-req
        b(0x98); str(o, transactionId)                 // X-Mms-Transaction-ID
        b(0x8D, 0x92)                                  // X-Mms-MMS-Version: 1.2
        b(0x89, 0x01, 0x81)                            // From: insert-address-token
        for (a in to) { b(0x97); str(o, address(a)) }  // To
        b(0x86, 0x81, 0x90, 0x81)                      // Delivery and read reports: no
        b(0x84, 0xA3)                                  // Content-Type: application/vnd.wap.multipart.mixed
        val data = text.toByteArray()
        // text/plain; charset=utf-8; name="text.txt"
        val ct = ByteArrayOutputStream().apply { write(0x83); write(0x81); write(0xEA); write(0x85); str(this, "text.txt") }.toByteArray()
        val headers = ByteArrayOutputStream().apply {
            write(ct.size); write(ct)                  // value length < 31, one octet
            write(0x8E); str(this, "text.txt")         // Content-Location
        }.toByteArray()
        uintvar(o, 1)
        uintvar(o, headers.size); uintvar(o, data.size)
        o.write(headers); o.write(data)
        return o.toByteArray()
    }

    private fun address(a: String): String {
        if ('@' in a) return a
        val n = a.filter { it.isDigit() || it == '+' }
        require(n.any { it.isDigit() }) { "not a phone number" }
        return "$n/TYPE=PLMN"
    }
    private fun str(o: ByteArrayOutputStream, s: String) {
        require(s.all { it.code in 0x20..0x7e })
        o.write(s.toByteArray(Charsets.US_ASCII)); o.write(0)
    }
    internal fun uintvar(o: ByteArrayOutputStream, v: Int) {
        var shift = 28
        while (shift > 0 && (v ushr shift) == 0) shift -= 7
        while (shift > 0) { o.write(((v ushr shift) and 0x7f) or 0x80); shift -= 7 }
        o.write(v and 0x7f)
    }
}
